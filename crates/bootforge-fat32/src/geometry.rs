//! Volume geometry selection (cluster size, FAT size) and boot-sector layout.

use crate::FatError;

/// Largest partition this implementation will format. The FAT is held in memory while
/// writing (4 bytes per cluster), so the cap bounds memory use (about 32 MiB at the cap).
pub const MAX_PARTITION_BYTES: u64 = 256 << 30;

pub const RESERVED_SECTORS: u32 = 32;
pub const NUM_FATS: u32 = 2;
pub const MIN_CLUSTERS: u64 = 65_525;
pub const MAX_CLUSTERS: u64 = 0x0FFF_FFF4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Geometry {
    pub bytes_per_sector: u32,
    pub sectors_per_cluster: u32,
    pub reserved_sectors: u32,
    pub fat_sectors: u32,
    pub total_sectors: u64,
    pub clusters: u32,
}

impl Geometry {
    pub fn cluster_bytes(&self) -> u64 {
        self.bytes_per_sector as u64 * self.sectors_per_cluster as u64
    }
    pub fn fat_start(&self) -> u64 {
        self.reserved_sectors as u64
    }
    pub fn data_start(&self) -> u64 {
        self.reserved_sectors as u64 + NUM_FATS as u64 * self.fat_sectors as u64
    }
    /// First sector of cluster `c` (c >= 2), relative to the partition.
    pub fn cluster_sector(&self, c: u32) -> u64 {
        self.data_start() + (c as u64 - 2) * self.sectors_per_cluster as u64
    }
    /// Bytes of file data the volume can hold (all data clusters).
    pub fn data_capacity(&self) -> u64 {
        self.clusters as u64 * self.cluster_bytes()
    }
}

fn target_cluster_bytes(total_bytes: u64) -> u64 {
    const MIB: u64 = 1 << 20;
    const GIB: u64 = 1 << 30;
    if total_bytes <= 260 * MIB {
        512
    } else if total_bytes <= 8 * GIB {
        4096
    } else if total_bytes <= 16 * GIB {
        8192
    } else if total_bytes <= 32 * GIB {
        16384
    } else {
        32768
    }
}

/// Picks the geometry for a partition of `sectors` sectors of `bps` bytes, or says why FAT32 cannot be used.
pub fn choose_geometry(sectors: u64, bps: u32) -> Result<Geometry, FatError> {
    if !matches!(bps, 512 | 1024 | 2048 | 4096) {
        return Err(FatError::Unsupported(format!("sector size {bps}")));
    }
    let total_bytes = sectors
        .checked_mul(bps as u64)
        .ok_or_else(|| FatError::TooSmall("partition size overflow".into()))?;
    if total_bytes > MAX_PARTITION_BYTES {
        return Err(FatError::Unsupported(format!(
            "partitions above {} GiB are not formatted by this build",
            MAX_PARTITION_BYTES >> 30
        )));
    }
    let mut cluster_bytes = target_cluster_bytes(total_bytes).max(bps as u64);
    loop {
        let spc = (cluster_bytes / bps as u64) as u32;
        if spc == 0 || spc > 128 {
            return Err(FatError::TooSmall("no valid cluster size".into()));
        }
        if let Some(g) = try_geometry(sectors, bps, spc) {
            return Ok(g);
        }
        // Too few clusters at this size: try a smaller cluster, if one exists.
        if spc == 1 {
            let min = (MIN_CLUSTERS * bps as u64) / 1_000_000;
            return Err(FatError::TooSmall(format!(
                "a FAT32 volume needs at least {MIN_CLUSTERS} clusters (about {min} MB); this partition is {} bytes",
                total_bytes
            )));
        }
        cluster_bytes /= 2;
    }
}

fn try_geometry(sectors: u64, bps: u32, spc: u32) -> Option<Geometry> {
    let reserved = RESERVED_SECTORS as u64;
    if sectors <= reserved {
        return None;
    }
    let tmp = sectors - reserved;
    let per_sector = (bps / 4) as u64; // FAT entries per sector
                                       // F >= (tmp + 2*spc) / (spc * entries_per_sector + nfats)
    let mut fat = (tmp + 2 * spc as u64).div_ceil(spc as u64 * per_sector + NUM_FATS as u64);
    loop {
        let used = NUM_FATS as u64 * fat;
        if used >= tmp {
            return None;
        }
        let clusters = (tmp - used) / spc as u64;
        if (clusters + 2) * 4 <= fat * bps as u64 {
            if !(MIN_CLUSTERS..=MAX_CLUSTERS).contains(&clusters) {
                return None;
            }
            return Some(Geometry {
                bytes_per_sector: bps,
                sectors_per_cluster: spc,
                reserved_sectors: RESERVED_SECTORS,
                fat_sectors: fat as u32,
                total_sectors: sectors,
                clusters: clusters as u32,
            });
        }
        fat += 1;
    }
}

/// Serialises the boot sector (also used, identically, for the backup at sector 6).
pub fn boot_sector(g: &Geometry, hidden_sectors: u32, volume_id: u32, label: &[u8; 11]) -> Vec<u8> {
    let bps = g.bytes_per_sector as usize;
    let mut b = vec![0u8; bps];
    b[0..3].copy_from_slice(&[0xEB, 0x58, 0x90]);
    b[3..11].copy_from_slice(b"BOOTFRGE");
    b[11..13].copy_from_slice(&(g.bytes_per_sector as u16).to_le_bytes());
    b[13] = g.sectors_per_cluster as u8;
    b[14..16].copy_from_slice(&(g.reserved_sectors as u16).to_le_bytes());
    b[16] = NUM_FATS as u8;
    // root entries (17..19) and 16-bit sector count (19..21) are 0 on FAT32
    b[21] = 0xF8;
    // 16-bit FAT size (22..24) is 0 on FAT32
    b[24..26].copy_from_slice(&63u16.to_le_bytes());
    b[26..28].copy_from_slice(&255u16.to_le_bytes());
    b[28..32].copy_from_slice(&hidden_sectors.to_le_bytes());
    let total32 = if g.total_sectors <= u32::MAX as u64 {
        g.total_sectors as u32
    } else {
        0
    };
    b[32..36].copy_from_slice(&total32.to_le_bytes());
    b[36..40].copy_from_slice(&g.fat_sectors.to_le_bytes());
    b[44..48].copy_from_slice(&2u32.to_le_bytes()); // root directory cluster
    b[48..50].copy_from_slice(&1u16.to_le_bytes()); // FSInfo sector
    b[50..52].copy_from_slice(&6u16.to_le_bytes()); // backup boot sector
    b[64] = 0x80;
    b[66] = 0x29;
    b[67..71].copy_from_slice(&volume_id.to_le_bytes());
    b[71..82].copy_from_slice(label);
    b[82..90].copy_from_slice(b"FAT32   ");
    b[510] = 0x55;
    b[511] = 0xAA;
    if bps > 512 {
        b[bps - 2] = 0x55;
        b[bps - 1] = 0xAA;
    }
    b
}

pub fn fsinfo_sector(bps: usize, free_clusters: u32, next_free: u32) -> Vec<u8> {
    let mut b = vec![0u8; bps];
    b[0..4].copy_from_slice(&0x4161_5252u32.to_le_bytes());
    b[484..488].copy_from_slice(&0x6141_7272u32.to_le_bytes());
    b[488..492].copy_from_slice(&free_clusters.to_le_bytes());
    b[492..496].copy_from_slice(&next_free.to_le_bytes());
    b[508..512].copy_from_slice(&0xAA55_0000u32.to_le_bytes());
    b
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn geometry_is_consistent_across_sizes_and_sector_sizes() {
        for &bps in &[512u32, 4096] {
            for &mb in &[
                40u64, 100, 260, 300, 4096, 8192, 16384, 32768, 65536, 262144,
            ] {
                let sectors = mb * (1 << 20) / bps as u64;
                if bps == 4096 && mb < 260 {
                    // 4096-byte clusters at minimum: FAT32 needs about 268 MB, so this must be refused.
                    assert!(
                        matches!(choose_geometry(sectors, bps), Err(FatError::TooSmall(_))),
                        "{mb} MiB @{bps}"
                    );
                    continue;
                }
                let g = choose_geometry(sectors, bps)
                    .unwrap_or_else(|e| panic!("{mb} MiB @{bps}: {e}"));
                assert!(g.clusters as u64 >= MIN_CLUSTERS);
                // The FAT must be able to index every cluster, and the layout must fit.
                assert!((g.clusters as u64 + 2) * 4 <= g.fat_sectors as u64 * bps as u64);
                assert!(
                    g.data_start() + g.clusters as u64 * g.sectors_per_cluster as u64 <= sectors
                );
                // And it must not waste more than a cluster's worth of FAT slack plus one cluster.
                let slack =
                    sectors - g.data_start() - g.clusters as u64 * g.sectors_per_cluster as u64;
                assert!(
                    slack < g.sectors_per_cluster as u64 + 2 * g.sectors_per_cluster as u64 + 8,
                    "{mb}MiB slack {slack}"
                );
            }
        }
    }

    #[test]
    fn too_small_and_too_large_are_refused() {
        assert!(matches!(
            choose_geometry(1000, 512),
            Err(FatError::TooSmall(_))
        ));
        assert!(matches!(
            choose_geometry(30 * 1024 * 1024 / 512, 512),
            Err(FatError::TooSmall(_))
        ));
        assert!(matches!(
            choose_geometry((512u64 << 30) / 512, 512),
            Err(FatError::Unsupported(_))
        ));
        assert!(matches!(
            choose_geometry(100_000, 777),
            Err(FatError::Unsupported(_))
        ));
    }
}
