//! Read-only, tolerant directory listing of FAT12/16/32 volumes written by any tool.
//!
//! This is deliberately separate from [`crate::verify`], which is strict because it checks volumes this
//! crate wrote. A boot-media check has to cope with volumes made by Windows, Linux or other writers, so
//! this reader reports what it can read and never repairs or writes anything.
//! Not provided: exFAT, NTFS, writing, long-name checksum enforcement.

use crate::{FatError, PartIo};
use bootforge_core::BlockDevice;

const MAX_ENTRIES_PER_DIR: usize = 4096;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FatType {
    Fat12,
    Fat16,
    Fat32,
}

impl FatType {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Fat12 => "FAT12",
            Self::Fat16 => "FAT16",
            Self::Fat32 => "FAT32",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FatEntry {
    pub name: String,
    pub is_dir: bool,
    pub size: u32,
}

pub struct FatReader<'a> {
    io: PartIo<'a>,
    fat_type: FatType,
    bps: u64,
    spc: u64,
    fat_start: u64,
    root_cluster: u32,
    root_dir_start: u64,
    root_dir_sectors: u64,
    data_start: u64,
    clusters: u32,
    label: String,
}

fn le16(b: &[u8], o: usize) -> u64 {
    u16::from_le_bytes([b[o], b[o + 1]]) as u64
}
fn le32(b: &[u8], o: usize) -> u64 {
    u32::from_le_bytes(b[o..o + 4].try_into().unwrap()) as u64
}

impl<'a> FatReader<'a> {
    /// Opens the volume whose first sector is `start_lba`. Errors if the sector is not a FAT boot sector.
    pub fn open(
        dev: &'a mut dyn BlockDevice,
        start_lba: u64,
        sectors: u64,
    ) -> Result<Self, FatError> {
        let bs = dev.logical_block_size()? as usize;
        let mut io = PartIo {
            dev,
            start_lba,
            sectors,
            bs,
        };
        let mut b = vec![0u8; bs];
        io.read(0, &mut b)?;
        if b[510] != 0x55 || b[511] != 0xAA {
            return Err(FatError::Corrupt("no boot sector signature".into()));
        }
        let bps = le16(&b, 11);
        if bps as usize != bs {
            return Err(FatError::Unsupported(format!(
                "bytes per sector {bps} differs from the device block size {bs}"
            )));
        }
        let spc = b[13] as u64;
        let reserved = le16(&b, 14);
        let nfats = b[16] as u64;
        let root_entries = le16(&b, 17);
        let total = if le16(&b, 19) != 0 {
            le16(&b, 19)
        } else {
            le32(&b, 32)
        };
        let fat_sectors = if le16(&b, 22) != 0 {
            le16(&b, 22)
        } else {
            le32(&b, 36)
        };
        if spc == 0 || !spc.is_power_of_two() || nfats == 0 || reserved == 0 || fat_sectors == 0 {
            return Err(FatError::Corrupt(
                "boot sector fields are not those of a FAT volume".into(),
            ));
        }
        let root_dir_sectors = (root_entries * 32).div_ceil(bps);
        let meta = reserved + nfats * fat_sectors + root_dir_sectors;
        if total <= meta || total > sectors {
            return Err(FatError::Corrupt(
                "sector counts do not fit the partition".into(),
            ));
        }
        let clusters = (total - meta) / spc;
        let fat_type = if clusters < 4085 {
            FatType::Fat12
        } else if clusters < 65525 {
            FatType::Fat16
        } else {
            FatType::Fat32
        };
        if fat_type == FatType::Fat32 && root_entries != 0 {
            return Err(FatError::Corrupt(
                "FAT32 volume with a fixed root directory".into(),
            ));
        }
        let label_off = if fat_type == FatType::Fat32 { 71 } else { 43 };
        let label = String::from_utf8_lossy(&b[label_off..label_off + 11])
            .trim_end()
            .to_string();
        Ok(Self {
            io,
            fat_type,
            bps,
            spc,
            fat_start: reserved,
            root_cluster: le32(&b, 44) as u32,
            root_dir_start: reserved + nfats * fat_sectors,
            root_dir_sectors,
            data_start: meta,
            clusters: clusters as u32,
            label,
        })
    }

    pub fn fat_type(&self) -> FatType {
        self.fat_type
    }

    pub fn label(&self) -> &str {
        &self.label
    }

    fn fat_bytes(&mut self, offset: u64, len: usize) -> Result<Vec<u8>, FatError> {
        let first = offset / self.bps;
        let last = (offset + len as u64 - 1) / self.bps;
        let mut buf = vec![0u8; ((last - first + 1) * self.bps) as usize];
        self.io.read(self.fat_start + first, &mut buf)?;
        let s = (offset - first * self.bps) as usize;
        Ok(buf[s..s + len].to_vec())
    }

    /// The cluster after `c`, or `None` at the end of the chain.
    fn next(&mut self, c: u32) -> Result<Option<u32>, FatError> {
        let n = match self.fat_type {
            FatType::Fat32 => {
                let v = self.fat_bytes(c as u64 * 4, 4)?;
                u32::from_le_bytes(v[..4].try_into().unwrap()) & 0x0FFF_FFFF
            }
            FatType::Fat16 => {
                let v = self.fat_bytes(c as u64 * 2, 2)?;
                u16::from_le_bytes([v[0], v[1]]) as u32
            }
            FatType::Fat12 => {
                let v = self.fat_bytes(c as u64 * 3 / 2, 2)?;
                let w = u16::from_le_bytes([v[0], v[1]]) as u32;
                if c % 2 == 1 {
                    w >> 4
                } else {
                    w & 0xFFF
                }
            }
        };
        let eoc = match self.fat_type {
            FatType::Fat32 => 0x0FFF_FFF8,
            FatType::Fat16 => 0xFFF8,
            FatType::Fat12 => 0xFF8,
        };
        if n >= eoc || n < 2 || n > self.clusters + 1 {
            Ok(None)
        } else {
            Ok(Some(n))
        }
    }

    fn read_chain(&mut self, first: u32) -> Result<Vec<u8>, FatError> {
        let mut out = Vec::new();
        let mut c = first;
        let mut steps = 0u64;
        let cb = (self.spc * self.bps) as usize;
        loop {
            if c < 2 || c > self.clusters + 1 {
                return Err(FatError::Corrupt(format!(
                    "cluster {c} is outside the volume"
                )));
            }
            let mut buf = vec![0u8; cb];
            self.io
                .read(self.data_start + (c as u64 - 2) * self.spc, &mut buf)?;
            out.extend_from_slice(&buf);
            if out.len() > MAX_ENTRIES_PER_DIR * 32 * 8 {
                return Err(FatError::Corrupt("directory is implausibly large".into()));
            }
            steps += 1;
            if steps > self.clusters as u64 + 1 {
                return Err(FatError::Corrupt("cluster chain loops".into()));
            }
            match self.next(c)? {
                Some(n) => c = n,
                None => return Ok(out),
            }
        }
    }

    fn dir_bytes(&mut self, cluster: Option<u32>) -> Result<Vec<u8>, FatError> {
        match cluster {
            None if self.fat_type == FatType::Fat32 => self.read_chain(self.root_cluster),
            None => {
                let mut buf = vec![0u8; (self.root_dir_sectors * self.bps) as usize];
                self.io.read(self.root_dir_start, &mut buf)?;
                Ok(buf)
            }
            Some(c) => self.read_chain(c),
        }
    }

    fn parse(data: &[u8]) -> Vec<(FatEntry, u32)> {
        let mut out = Vec::new();
        let mut lfn: Vec<(u8, [u16; 13])> = Vec::new();
        for e in data.chunks_exact(32) {
            if e[0] == 0 {
                break;
            }
            if e[0] == 0xE5 {
                lfn.clear();
                continue;
            }
            let attr = e[11];
            if attr & 0x3F == 0x0F {
                let mut u = [0u16; 13];
                for (k, x) in u.iter_mut().enumerate() {
                    let off = match k {
                        0..=4 => 1 + k * 2,
                        5..=10 => 14 + (k - 5) * 2,
                        _ => 28 + (k - 11) * 2,
                    };
                    *x = le16(e, off) as u16;
                }
                lfn.push((e[0] & 0x3F, u));
                continue;
            }
            if attr & 0x08 != 0 {
                lfn.clear();
                continue;
            }
            let short = {
                let base = String::from_utf8_lossy(&e[..8]).trim_end().to_string();
                let ext = String::from_utf8_lossy(&e[8..11]).trim_end().to_string();
                if ext.is_empty() {
                    base
                } else {
                    format!("{base}.{ext}")
                }
            };
            let name = if lfn.is_empty() {
                short
            } else {
                lfn.sort_by_key(|x| x.0);
                let units: Vec<u16> = lfn.iter().flat_map(|x| x.1).collect();
                let end = units.iter().position(|&u| u == 0).unwrap_or(units.len());
                String::from_utf16_lossy(&units[..end])
            };
            lfn.clear();
            if name == "." || name == ".." {
                continue;
            }
            let cluster = ((le16(e, 20) as u32) << 16) | le16(e, 26) as u32;
            out.push((
                FatEntry {
                    name,
                    is_dir: attr & 0x10 != 0,
                    size: le32(e, 28) as u32,
                },
                cluster,
            ));
            if out.len() >= MAX_ENTRIES_PER_DIR {
                break;
            }
        }
        out
    }

    /// Lists `path` ("" or "/" is the root). `Ok(None)` when a component does not exist or is not a
    /// directory. Names are matched without regard to case, as FAT does.
    pub fn list_dir(&mut self, path: &str) -> Result<Option<Vec<FatEntry>>, FatError> {
        let mut cluster: Option<u32> = None;
        for comp in path.split('/').filter(|c| !c.is_empty()) {
            let entries = Self::parse(&self.dir_bytes(cluster)?);
            let Some((_, c)) = entries
                .into_iter()
                .find(|(e, _)| e.is_dir && e.name.eq_ignore_ascii_case(comp))
            else {
                return Ok(None);
            };
            // A subdirectory entry that points to cluster 0 means the root.
            cluster = if c == 0 { None } else { Some(c) };
        }
        Ok(Some(
            Self::parse(&self.dir_bytes(cluster)?)
                .into_iter()
                .map(|(e, _)| e)
                .collect(),
        ))
    }
}
