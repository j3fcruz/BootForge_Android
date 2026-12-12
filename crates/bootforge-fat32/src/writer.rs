//! FAT32 formatter and file writer.
//!
//! Layout decisions: 32 reserved sectors with the boot sector at 0, FSInfo at 1, a backup boot sector
//! at 6 and backup FSInfo at 7; two FATs; root directory at cluster 2. Files are allocated as one
//! contiguous run of clusters. All timestamps are a fixed date so the result is reproducible.
//!
//! Crash behaviour: the boot sector (sector 0) is written last, after all data, directories and
//! FATs, so a volume interrupted mid-way never presents a valid boot sector.

use crate::geometry::{boot_sector, choose_geometry, fsinfo_sector, Geometry, NUM_FATS};
use crate::names::{lfn_entries, long_name_units, make_short, short_checksum};
use crate::{FatError, PartIo};
use bootforge_core::BlockDevice;
use std::collections::{HashMap, HashSet};

const EOC: u32 = 0x0FFF_FFFF;
const FIXED_DATE: u16 = (20 << 9) | (1 << 5) | 1; // 2000-01-01
const MAX_DIR_BYTES: usize = 2 << 20; // FAT directories hold at most 65536 entries
const WRITE_CHUNK: usize = 1 << 20;

/// Receives file data pushed by the caller's fill closure.
pub type FileSink<'a> = &'a mut dyn FnMut(&[u8]) -> Result<(), FatError>;

struct DirState {
    clusters: Vec<u32>,
    data: Vec<u8>,
    names: HashSet<String>,
    shorts: HashSet<[u8; 11]>,
}

pub struct Fat32Writer<'a> {
    io: PartIo<'a>,
    g: Geometry,
    fat: Vec<u32>,
    next_free: u32,
    used: u32,
    dirs: Vec<DirState>,
    /// lowercase directory path -> index in `dirs`
    dir_index: HashMap<String, usize>,
    label: [u8; 11],
    volume_id: u32,
    hidden: u32,
    files: u64,
}

/// What a finished volume looks like.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VolumeSummary {
    pub geometry: Geometry,
    pub files: u64,
    pub directories: u64,
    pub used_clusters: u32,
}

/// FAT volume labels: up to 11 characters, uppercase, limited character set.
pub fn sanitize_label(s: &str) -> [u8; 11] {
    let mut out = [b' '; 11];
    let cleaned: Vec<u8> = s
        .chars()
        .map(|c| c.to_ascii_uppercase())
        .map(|c| {
            if c.is_ascii_alphanumeric() || "-_ !#$%&'()@^`{}~".contains(c) {
                c as u8
            } else {
                b'_'
            }
        })
        .take(11)
        .collect();
    out[..cleaned.len()].copy_from_slice(&cleaned);
    if cleaned.is_empty() || out.iter().all(|&b| b == b' ') {
        out[..9].copy_from_slice(b"BOOTFORGE");
    }
    // A label may not start with a space.
    if out[0] == b' ' {
        out[0] = b'_';
    }
    out
}

impl<'a> Fat32Writer<'a> {
    /// Starts a new volume covering `sectors` sectors from `start_lba`. Nothing is written to the
    /// device until files are added and [`finish`](Self::finish) is called.
    pub fn format(
        dev: &'a mut dyn BlockDevice,
        start_lba: u64,
        sectors: u64,
        label: &str,
        volume_id: u32,
    ) -> Result<Self, FatError> {
        let bs = dev.logical_block_size()?;
        let g = choose_geometry(sectors, bs)?;
        let cap_blocks = dev.capacity_blocks()?;
        if start_lba
            .checked_add(sectors)
            .is_none_or(|e| e > cap_blocks)
        {
            return Err(FatError::TooSmall(
                "partition extends beyond the device".into(),
            ));
        }
        let mut fat = vec![0u32; g.clusters as usize + 2];
        fat[0] = 0x0FFF_FFF8;
        fat[1] = EOC;
        fat[2] = EOC; // root directory: one cluster to start with
        let mut w = Fat32Writer {
            io: PartIo {
                dev,
                start_lba,
                sectors,
                bs: bs as usize,
            },
            g,
            fat,
            next_free: 3,
            used: 1,
            dirs: vec![],
            dir_index: HashMap::new(),
            label: sanitize_label(label),
            volume_id,
            hidden: start_lba.min(u32::MAX as u64) as u32,
            files: 0,
        };
        let mut root = DirState {
            clusters: vec![2],
            data: vec![],
            names: HashSet::new(),
            shorts: HashSet::new(),
        };
        // Volume label entry.
        let mut e = [0u8; 32];
        e[..11].copy_from_slice(&w.label);
        e[11] = 0x08;
        stamp(&mut e);
        root.data.extend_from_slice(&e);
        w.dirs.push(root);
        w.dir_index.insert(String::new(), 0);
        Ok(w)
    }

    pub fn geometry(&self) -> Geometry {
        self.g
    }

    pub fn free_bytes(&self) -> u64 {
        (self.g.clusters - self.used) as u64 * self.g.cluster_bytes()
    }

    fn alloc_run(&mut self, n: u32) -> Result<u32, FatError> {
        let first = self.next_free;
        let last = first as u64 + n as u64 - 1;
        if n == 0 || last > self.g.clusters as u64 + 1 {
            return Err(FatError::Full(format!(
                "need {n} more clusters but only {} are free",
                self.g.clusters as u64 + 2 - first as u64
            )));
        }
        for c in first..first + n - 1 {
            self.fat[c as usize] = c + 1;
        }
        self.fat[(first + n - 1) as usize] = EOC;
        self.next_free += n;
        self.used += n;
        Ok(first)
    }

    fn append_entries(&mut self, dir: usize, entries: &[[u8; 32]]) -> Result<(), FatError> {
        let need = entries.len() * 32;
        if self.dirs[dir].data.len() + need > MAX_DIR_BYTES {
            return Err(FatError::Full(
                "a FAT directory cannot hold more than 65536 entries".into(),
            ));
        }
        let cb = self.g.cluster_bytes() as usize;
        while self.dirs[dir].data.len() + need > self.dirs[dir].clusters.len() * cb {
            let c = self.alloc_run(1)?;
            let last = *self.dirs[dir]
                .clusters
                .last()
                .expect("directories have a cluster");
            self.fat[last as usize] = c;
            self.dirs[dir].clusters.push(c);
        }
        for e in entries {
            self.dirs[dir].data.extend_from_slice(e);
        }
        Ok(())
    }

    /// Adds a name to `dir`; returns the entries appended.
    fn add_entry(
        &mut self,
        dir: usize,
        name: &str,
        attr: u8,
        cluster: u32,
        size: u32,
    ) -> Result<(), FatError> {
        let units = long_name_units(name)?;
        let key = name.to_lowercase();
        if self.dirs[dir].names.contains(&key) {
            return Err(FatError::InvalidName(format!(
                "{name:?}: duplicate name in directory"
            )));
        }
        let shorts = self.dirs[dir].shorts.clone();
        let (short, needs_lfn) = make_short(name, &|s| shorts.contains(s))?;
        let mut entries: Vec<[u8; 32]> = vec![];
        if needs_lfn {
            entries.extend(lfn_entries(&units, short_checksum(&short)));
        }
        let mut e = [0u8; 32];
        e[..11].copy_from_slice(&short);
        e[11] = attr;
        stamp(&mut e);
        e[20..22].copy_from_slice(&((cluster >> 16) as u16).to_le_bytes());
        e[26..28].copy_from_slice(&(cluster as u16).to_le_bytes());
        e[28..32].copy_from_slice(&size.to_le_bytes());
        entries.push(e);
        self.append_entries(dir, &entries)?;
        self.dirs[dir].names.insert(key);
        self.dirs[dir].shorts.insert(short);
        Ok(())
    }

    /// Creates `path` (and any missing parents). Existing directories are left alone.
    pub fn ensure_dir(&mut self, path: &str) -> Result<usize, FatError> {
        let mut cur = String::new();
        let mut idx = 0usize;
        for comp in path.split('/').filter(|c| !c.is_empty()) {
            let next = if cur.is_empty() {
                comp.to_lowercase()
            } else {
                format!("{cur}/{}", comp.to_lowercase())
            };
            if let Some(&i) = self.dir_index.get(&next) {
                idx = i;
                cur = next;
                continue;
            }
            let parent = idx;
            let cluster = self.alloc_run(1)?;
            self.add_entry(parent, comp, 0x10, cluster, 0)?;
            let parent_cluster = if parent == 0 {
                0
            } else {
                self.dirs[parent].clusters[0]
            };
            let mut dot = [0u8; 32];
            dot[..11].copy_from_slice(b".          ");
            dot[11] = 0x10;
            stamp(&mut dot);
            dot[20..22].copy_from_slice(&((cluster >> 16) as u16).to_le_bytes());
            dot[26..28].copy_from_slice(&(cluster as u16).to_le_bytes());
            let mut dd = [0u8; 32];
            dd[..11].copy_from_slice(b"..         ");
            dd[11] = 0x10;
            stamp(&mut dd);
            dd[20..22].copy_from_slice(&((parent_cluster >> 16) as u16).to_le_bytes());
            dd[26..28].copy_from_slice(&(parent_cluster as u16).to_le_bytes());
            let mut st = DirState {
                clusters: vec![cluster],
                data: vec![],
                names: HashSet::new(),
                shorts: HashSet::new(),
            };
            st.data.extend_from_slice(&dot);
            st.data.extend_from_slice(&dd);
            self.dirs.push(st);
            idx = self.dirs.len() - 1;
            self.dir_index.insert(next.clone(), idx);
            cur = next;
        }
        Ok(idx)
    }

    /// Creates a file of exactly `size` bytes, calling `fill` once; `fill` must push exactly `size` bytes.
    pub fn write_file(
        &mut self,
        path: &str,
        size: u64,
        fill: &mut dyn FnMut(FileSink<'_>) -> Result<(), FatError>,
    ) -> Result<(), FatError> {
        if size > 0xFFFF_FFFF {
            return Err(FatError::TooSmall(format!(
                "{path:?} is {size} bytes; FAT32 files are limited to 4 GiB - 1"
            )));
        }
        let (dir_path, name) = match path.rsplit_once('/') {
            Some((d, n)) => (d, n),
            None => ("", path),
        };
        let dir = self.ensure_dir(dir_path)?;
        let cb = self.g.cluster_bytes();
        let n_clusters = size.div_ceil(cb) as u32;
        let first = if n_clusters == 0 {
            0
        } else {
            self.alloc_run(n_clusters)?
        };
        self.add_entry(dir, name, 0x20, first, size as u32)?;
        self.files += 1;
        if n_clusters == 0 {
            // Still let the caller confirm the file is empty.
            return fill(&mut |c: &[u8]| {
                if c.is_empty() {
                    Ok(())
                } else {
                    Err(FatError::Usage(format!(
                        "{path:?}: data pushed into an empty file"
                    )))
                }
            });
        }
        let bps = self.io.bs;
        let start_sector = self.g.cluster_sector(first);
        let total_sectors = n_clusters as u64 * self.g.sectors_per_cluster as u64;
        let mut written_sectors: u64 = 0;
        let mut pushed: u64 = 0;
        let mut buf: Vec<u8> = Vec::with_capacity(WRITE_CHUNK + bps);
        {
            let io = &mut self.io;
            let mut sink = |chunk: &[u8]| -> Result<(), FatError> {
                pushed += chunk.len() as u64;
                if pushed > size {
                    return Err(FatError::Usage(format!(
                        "{path:?}: more data than the declared {size} bytes"
                    )));
                }
                buf.extend_from_slice(chunk);
                if buf.len() >= WRITE_CHUNK {
                    let n = buf.len() / bps * bps;
                    io.write(start_sector + written_sectors, &buf[..n])?;
                    written_sectors += (n / bps) as u64;
                    buf.drain(..n);
                }
                Ok(())
            };
            fill(&mut sink)?;
        }
        if pushed != size {
            return Err(FatError::Usage(format!(
                "{path:?}: {pushed} bytes supplied for a declared size of {size}"
            )));
        }
        // Flush the tail and zero the rest of the final cluster so the result is deterministic.
        let tail_sectors = (buf.len().div_ceil(bps)) as u64;
        let zero_sectors = total_sectors - written_sectors - tail_sectors;
        buf.resize(tail_sectors as usize * bps, 0);
        buf.resize(buf.len() + zero_sectors as usize * bps, 0);
        self.io.write(start_sector + written_sectors, &buf)?;
        Ok(())
    }

    /// Writes directories, FATs, FSInfo and finally the boot sector.
    pub fn finish(mut self) -> Result<VolumeSummary, FatError> {
        let bps = self.io.bs;
        let cb = self.g.cluster_bytes() as usize;
        // Directories.
        for i in 0..self.dirs.len() {
            let clusters = self.dirs[i].clusters.clone();
            let mut data = std::mem::take(&mut self.dirs[i].data);
            data.resize(clusters.len() * cb, 0);
            for (k, c) in clusters.iter().enumerate() {
                self.io
                    .write(self.g.cluster_sector(*c), &data[k * cb..(k + 1) * cb])?;
            }
        }
        // FAT copies.
        let mut fat_bytes = Vec::with_capacity(self.g.fat_sectors as usize * bps);
        for e in &self.fat {
            fat_bytes.extend_from_slice(&(e & 0x0FFF_FFFF).to_le_bytes());
        }
        fat_bytes.resize(self.g.fat_sectors as usize * bps, 0);
        for copy in 0..NUM_FATS as u64 {
            let base = self.g.fat_start() + copy * self.g.fat_sectors as u64;
            let step = (WRITE_CHUNK / bps).max(1) * bps;
            let mut off = 0;
            while off < fat_bytes.len() {
                let end = (off + step).min(fat_bytes.len());
                self.io
                    .write(base + (off / bps) as u64, &fat_bytes[off..end])?;
                off = end;
            }
        }
        // Reserved area: everything except sector 0, first.
        let free = self.g.clusters - self.used;
        let boot = boot_sector(&self.g, self.hidden, self.volume_id, &self.label);
        let fsinfo = fsinfo_sector(bps, free, self.next_free);
        let mut sig = vec![0u8; bps];
        sig[510] = 0x55;
        sig[511] = 0xAA;
        if bps > 512 {
            sig[bps - 2] = 0x55;
            sig[bps - 1] = 0xAA;
        }
        let mut reserved = vec![0u8; self.g.reserved_sectors as usize * bps];
        let put = |r: &mut Vec<u8>, sector: usize, data: &[u8]| {
            r[sector * bps..(sector + 1) * bps].copy_from_slice(data)
        };
        put(&mut reserved, 1, &fsinfo);
        put(&mut reserved, 2, &sig);
        put(&mut reserved, 6, &boot);
        put(&mut reserved, 7, &fsinfo);
        put(&mut reserved, 8, &sig);
        self.io.write(1, &reserved[bps..])?;
        // Boot sector last: it is what makes the volume valid.
        self.io.write(0, &boot)?;
        self.io.dev.flush()?;
        Ok(VolumeSummary {
            geometry: self.g,
            files: self.files,
            directories: self.dirs.len() as u64 - 1,
            used_clusters: self.used,
        })
    }
}

fn stamp(e: &mut [u8; 32]) {
    e[14..16].copy_from_slice(&0u16.to_le_bytes()); // creation time
    e[16..18].copy_from_slice(&FIXED_DATE.to_le_bytes()); // creation date
    e[18..20].copy_from_slice(&FIXED_DATE.to_le_bytes()); // last access
    e[22..24].copy_from_slice(&0u16.to_le_bytes()); // write time
    e[24..26].copy_from_slice(&FIXED_DATE.to_le_bytes()); // write date
}
