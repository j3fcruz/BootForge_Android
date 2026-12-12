//! Minimal, bounds-checked ISO9660 reader (primary volume descriptor,
//! El Torito boot catalog, directory walking). Every length read from the
//! image is validated before use.

use std::io::{self, Read, Seek, SeekFrom};

pub const SECTOR: u64 = 2048;
const MAX_DIR_BYTES: u64 = 16 << 20;
const MAX_DESCRIPTORS: u64 = 64;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrimaryVolume {
    pub volume_id: String,
    pub volume_blocks: u64,
    pub block_size: u32,
    pub root_extent: u32,
    pub root_len: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct VolumeDescriptors {
    pub primary: Option<PrimaryVolume>,
    /// Joliet supplementary volume (UCS-2 names), when present.
    pub joliet: Option<PrimaryVolume>,
    pub boot_catalog_lba: Option<u32>,
    /// UDF volume recognition sequence found (BEA01 + NSR02/NSR03).
    pub udf: bool,
}

fn le32(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(b[o..o + 4].try_into().unwrap())
}

fn trim_id(b: &[u8]) -> String {
    String::from_utf8_lossy(b)
        .trim_end_matches([' ', '\0'])
        .to_string()
}

pub fn read_descriptors<R: Read + Seek>(
    r: &mut R,
    image_len: u64,
) -> io::Result<VolumeDescriptors> {
    let mut out = VolumeDescriptors::default();
    let mut bea = false;
    for i in 0..MAX_DESCRIPTORS {
        let off = (16 + i) * SECTOR;
        if off + SECTOR > image_len {
            break;
        }
        r.seek(SeekFrom::Start(off))?;
        let mut d = [0u8; SECTOR as usize];
        r.read_exact(&mut d)?;
        let id = &d[1..6];
        match id {
            b"CD001" => match d[0] {
                1 if out.primary.is_none() => {
                    let bs = u16::from_le_bytes([d[128], d[129]]) as u32;
                    if bs == 0 || !bs.is_power_of_two() {
                        continue;
                    }
                    out.primary = Some(PrimaryVolume {
                        volume_id: trim_id(&d[40..72]),
                        volume_blocks: le32(&d, 80) as u64,
                        block_size: bs,
                        root_extent: le32(&d, 156 + 2),
                        root_len: le32(&d, 156 + 10),
                    });
                }
                2 if out.joliet.is_none() && matches!(&d[88..91], b"%/@" | b"%/C" | b"%/E") => {
                    let bs = u16::from_le_bytes([d[128], d[129]]) as u32;
                    if bs != 0 && bs.is_power_of_two() {
                        let units = d[40..72]
                            .chunks_exact(2)
                            .map(|p| u16::from_be_bytes([p[0], p[1]]));
                        let label: String = char::decode_utf16(units)
                            .map(|c| c.unwrap_or('?'))
                            .collect::<String>()
                            .trim_end_matches([' ', '\0'])
                            .to_string();
                        out.joliet = Some(PrimaryVolume {
                            volume_id: label,
                            volume_blocks: le32(&d, 80) as u64,
                            block_size: bs,
                            root_extent: le32(&d, 156 + 2),
                            root_len: le32(&d, 156 + 10),
                        });
                    }
                }
                0 if d[7..30] == *b"EL TORITO SPECIFICATION" => {
                    out.boot_catalog_lba = Some(le32(&d, 71));
                }
                255 => {}
                _ => {}
            },
            b"BEA01" => bea = true,
            b"NSR02" | b"NSR03" if bea => out.udf = true,
            b"TEA01" => {}
            _ => {
                if i > 0 && out.primary.is_none() && !bea {
                    break;
                }
            }
        }
        if d[0] == 255 && id == b"CD001" {
            // set terminator; UDF VRS (BEA01..) follows immediately in bridge images
            continue;
        }
    }
    Ok(out)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BootPlatform {
    Bios,
    Efi,
    Other(u8),
}

/// Parse an El Torito catalog (at most 64 entries) and return the boot
/// platforms it advertises. Only bootable entries (0x88) are reported.
pub fn read_boot_platforms<R: Read + Seek>(
    r: &mut R,
    catalog_lba: u32,
    image_len: u64,
) -> io::Result<Vec<BootPlatform>> {
    let off = catalog_lba as u64 * SECTOR;
    if off + SECTOR > image_len {
        return Ok(vec![]);
    }
    r.seek(SeekFrom::Start(off))?;
    let mut c = [0u8; SECTOR as usize];
    r.read_exact(&mut c)?;
    if c[0] != 1 || c[30] != 0x55 || c[31] != 0xAA {
        return Ok(vec![]);
    }
    let plat = |p: u8| match p {
        0 => BootPlatform::Bios,
        0xEF => BootPlatform::Efi,
        o => BootPlatform::Other(o),
    };
    let mut out = Vec::new();
    if c[32] == 0x88 {
        out.push(plat(c[1]));
    }
    let mut i = 64;
    let mut section_plat = c[1];
    while i + 32 <= c.len() {
        match c[i] {
            0x90 | 0x91 => section_plat = c[i + 1],
            0x88 => out.push(plat(section_plat)),
            0x00 => {}
            _ => {}
        }
        if c[i] == 0x91 {
            // last header
        }
        i += 32;
    }
    out.dedup();
    Ok(out)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirEntry {
    pub name: String,
    pub is_dir: bool,
    pub extent: u32,
    pub size: u64,
}

fn normalize(name: &str) -> String {
    let n = name.split(';').next().unwrap_or(name);
    n.trim_end_matches('.').to_ascii_lowercase()
}

pub struct Iso<'a, R: Read + Seek> {
    r: &'a mut R,
    pv: PrimaryVolume,
    image_len: u64,
}

impl<'a, R: Read + Seek> Iso<'a, R> {
    pub fn new(r: &'a mut R, pv: PrimaryVolume, image_len: u64) -> Self {
        Self { r, pv, image_len }
    }

    fn read_dir_extent(&mut self, extent: u32, len: u32) -> io::Result<Vec<DirEntry>> {
        let bs = self.pv.block_size as u64;
        let len = len as u64;
        let start = extent as u64 * bs;
        if len == 0
            || len > MAX_DIR_BYTES
            || start.checked_add(len).is_none_or(|e| e > self.image_len)
        {
            return Ok(vec![]);
        }
        self.r.seek(SeekFrom::Start(start))?;
        let mut buf = vec![0u8; len as usize];
        self.r.read_exact(&mut buf)?;
        let mut out = Vec::new();
        let mut p = 0usize;
        while p < buf.len() {
            let l = buf[p] as usize;
            if l == 0 {
                // records never span sectors; skip to next sector boundary
                p = (p / SECTOR as usize + 1) * SECTOR as usize;
                continue;
            }
            if l < 34 || p + l > buf.len() {
                break;
            }
            let rec = &buf[p..p + l];
            let nlen = rec[32] as usize;
            if 33 + nlen > l {
                break;
            }
            let name_bytes = &rec[33..33 + nlen];
            if !(nlen == 1 && (name_bytes[0] == 0 || name_bytes[0] == 1)) {
                out.push(DirEntry {
                    name: String::from_utf8_lossy(name_bytes).to_string(),
                    is_dir: rec[25] & 2 != 0,
                    extent: le32(rec, 2),
                    size: le32(rec, 10) as u64,
                });
            }
            p += l;
            if out.len() > 100_000 {
                break;
            }
        }
        Ok(out)
    }

    /// Look up `a/b/c` (case-insensitive, version suffix ignored).
    pub fn find(&mut self, path: &str) -> io::Result<Option<DirEntry>> {
        let mut extent = self.pv.root_extent;
        let mut len = self.pv.root_len;
        let comps: Vec<&str> = path.split('/').filter(|c| !c.is_empty()).collect();
        let mut cur = None;
        for (i, comp) in comps.iter().enumerate() {
            let want = normalize(comp);
            let entries = self.read_dir_extent(extent, len)?;
            let Some(e) = entries.into_iter().find(|e| normalize(&e.name) == want) else {
                return Ok(None);
            };
            if i + 1 < comps.len() && !e.is_dir {
                return Ok(None);
            }
            extent = e.extent;
            len = e.size as u32;
            cur = Some(e);
        }
        Ok(cur)
    }
}
