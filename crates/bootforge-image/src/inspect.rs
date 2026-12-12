use crate::iso9660::{self, BootPlatform, Iso};
use bootforge_partition::{classify, parse_mbr, validate_mbr, TableKind};
use std::io::{self, Read, Seek, SeekFrom};

pub const FAT32_MAX_FILE: u64 = 0xFFFF_FFFF;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Container {
    Iso9660,
    /// UDF recognised but no usable ISO9660 tree.
    UdfOnly,
    RawDisk,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HybridKind {
    None,
    Mbr,
    Gpt,
    MbrAndGpt,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OsFamily {
    Linux,
    Windows,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Arch {
    X64,
    X86,
    Arm64,
    Arm,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IsoInfo {
    pub volume_id: String,
    pub volume_bytes: u64,
    pub bios_boot: bool,
    pub efi_boot: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowsInfo {
    pub install_image: Option<(String, u64)>,
    pub has_bootmgr: bool,
    /// install.wim/esd as recorded in ISO9660 is >= 4 GiB: FAT32 extraction
    /// requires splitting or a non-FAT32 boot strategy.
    pub install_exceeds_fat32: bool,
    /// ISO9660 stores 32-bit sizes. In an ISO9660/UDF bridge image a file of
    /// 4 GiB or more cannot be sized from ISO9660, so the size above may be
    /// capped or wrong and the UDF tree (not parsed) is authoritative.
    pub install_size_uncertain: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImageReport {
    pub size_bytes: u64,
    pub container: Container,
    pub iso: Option<IsoInfo>,
    pub hybrid: HybridKind,
    pub os: OsFamily,
    pub arch: Vec<Arch>,
    pub windows: Option<WindowsInfo>,
    pub linux_markers: Vec<String>,
    /// The readable file tree (UDF preferred, else Joliet/ISO9660), when there is one.
    pub tree: Option<TreeSummary>,
    /// Why the file tree could not be read, when it could not.
    pub tree_error: Option<String>,
    /// True when the image's own partition table is self-consistent and
    /// contained in the image, so a raw block copy preserves its boot layout.
    pub raw_write_viable: bool,
    pub warnings: Vec<String>,
    /// Well-known boot/installer paths that exist in the readable tree (lower-case, '/'-separated).
    /// Evidence for classification; no single entry is treated as proof by itself.
    pub probes: Vec<String>,
    /// Header facts of `.wim` / `.esd` files found under `sources/` (read from the first 208 bytes only).
    pub wim: Vec<WimMeta>,
    /// Directories holding their own Windows boot set (bootmgr plus a BCD and/or boot.sdi), wherever they are.
    /// Windows PE rescue discs keep these outside `sources/`.
    pub windows_boot_sets: Vec<WindowsBootSet>,
    /// Number of `.cfg` files under `boot/grub` (a GRUB menu with many entries is a multi-boot sign).
    pub grub_cfg_count: u32,
}

/// A directory that carries Windows boot-manager files by itself. Only names were checked; the BCD is not parsed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowsBootSet {
    /// Original-case directory path, "" for the image root.
    pub dir: String,
    pub bootmgr: bool,
    pub bcd: bool,
    pub boot_sdi: bool,
    /// `.wim` / `.esd` / `.swm` files in the same directory (original-case paths).
    pub wims: Vec<String>,
}

/// Facts read from a Windows imaging (WIM/ESD) header. Nothing beyond the fixed header is parsed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WimMeta {
    pub path: String,
    pub size: u64,
    /// The 8-byte signature and header size were what a WIM header must have.
    pub valid: bool,
    pub part_number: u16,
    pub total_parts: u16,
    pub image_count: u32,
    /// "none", "XPRESS", "LZX", "LZMS" or "unknown".
    pub compression: &'static str,
    pub version: u32,
    /// 1-based index of the image the WIM header marks as bootable, 0 when none is. A bootable image is
    /// consistent with Windows PE/RE/Setup media; it does not prove which one.
    pub boot_index: u32,
}

/// Paths looked up in the file tree as classification evidence. Order is the order they are reported in.
pub const PROBE_PATHS: &[&str] = &[
    // Windows
    "bootmgr",
    "bootmgr.efi",
    "boot/bcd",
    "boot/boot.sdi",
    "boot/etfsboot.com",
    "efi/microsoft/boot/bcd",
    "efi/microsoft/boot/efisys.bin",
    "sources/boot.wim",
    "boot/boot.wim",
    "sources/install.wim",
    "sources/install.esd",
    "sources/install.swm",
    "sources/setup.exe",
    "setup.exe",
    // EFI loaders
    "efi/boot/bootx64.efi",
    "efi/boot/bootia32.efi",
    "efi/boot/bootaa64.efi",
    "efi/boot/grubx64.efi",
    "efi/boot/mmx64.efi",
    // Linux / generic
    "boot/grub",
    "boot/grub/grub.cfg",
    "boot/grub/efi.img",
    "isolinux",
    "isolinux/isolinux.bin",
    "syslinux",
    "boot/syslinux",
    "casper",
    "live",
    "liveos",
    ".disk/info",
];

fn arch_from_efi_name(n: &str) -> Option<Arch> {
    match n {
        "bootx64.efi" => Some(Arch::X64),
        "bootia32.efi" => Some(Arch::X86),
        "bootaa64.efi" => Some(Arch::Arm64),
        "bootarm.efi" => Some(Arch::Arm),
        _ => None,
    }
}

const LINUX_MARKERS: &[&str] = &[
    "casper",
    "live",
    "isolinux",
    "syslinux",
    "boot/grub",
    "arch",
    "liveos",
    "loader/entries",
    "boot/syslinux",
    "install.amd",
    "install.386",
    "pool",
    ".disk",
];

/// Layout markers that belong to a Linux distribution's own media. The boot-loader names in
/// `LINUX_MARKERS` (boot/grub, isolinux, syslinux, boot/syslinux) are deliberately not in this list.
fn is_distro_marker(m: &str) -> bool {
    !matches!(m, "isolinux" | "syslinux" | "boot/grub" | "boot/syslinux")
}

pub fn inspect_image<R: Read + Seek>(r: &mut R) -> io::Result<ImageReport> {
    let size = r.seek(SeekFrom::End(0))?;
    r.seek(SeekFrom::Start(0))?;
    let mut head = vec![0u8; 1024.min(size as usize)];
    r.read_exact(&mut head)?;

    let mut rep = ImageReport {
        probes: vec![],
        wim: vec![],
        windows_boot_sets: vec![],
        grub_cfg_count: 0,
        size_bytes: size,
        container: Container::Unknown,
        iso: None,
        hybrid: HybridKind::None,
        os: OsFamily::Unknown,
        arch: vec![],
        windows: None,
        linux_markers: vec![],
        tree: None,
        tree_error: None,
        raw_write_viable: false,
        warnings: vec![],
    };
    if size == 0 {
        rep.warnings.push("image is empty".into());
        return Ok(rep);
    }
    if size % 512 != 0 {
        rep.warnings
            .push("image size is not a multiple of 512; final block will be zero padded".into());
    }

    // Partition-table based hybrid detection.
    let table = if head.len() >= 1024 {
        classify(&head)
    } else {
        TableKind::None
    };
    rep.hybrid = match table {
        TableKind::None => HybridKind::None,
        TableKind::Mbr => HybridKind::Mbr,
        TableKind::Gpt => HybridKind::Gpt,
        TableKind::MbrAndGpt => HybridKind::MbrAndGpt,
    };
    if rep.hybrid == HybridKind::Mbr || rep.hybrid == HybridKind::MbrAndGpt {
        if let Ok(m) = parse_mbr(&head) {
            let v = validate_mbr(&m, Some(size / 512));
            // An empty MBR (boot code only) does not describe a layout.
            let usable = !m.entries.is_empty() && v.is_ok();
            rep.raw_write_viable = usable;
            rep.warnings
                .extend(v.errors.iter().map(|e| format!("MBR: {e}")));
            if m.entries.is_empty() {
                rep.hybrid = if rep.hybrid == HybridKind::MbrAndGpt {
                    HybridKind::Gpt
                } else {
                    HybridKind::None
                };
            }
        }
    }
    if rep.hybrid == HybridKind::Gpt {
        rep.raw_write_viable = true;
    }

    // ISO9660 / UDF.
    let vd = iso9660::read_descriptors(r, size)?;
    // The file tree (UDF preferred) is the authority on names and sizes. A tree that cannot be
    // read is reported, and anything that depends on it is then treated as not known.
    let tree = if vd.primary.is_some() || vd.udf {
        match crate::tree::open_tree(r, size) {
            Ok(t) => Some(t),
            Err(e) => {
                rep.tree_error = Some(e.to_string());
                rep.warnings
                    .push(format!("file tree could not be read: {e}"));
                None
            }
        }
    } else {
        None
    };
    if let Some(t) = &tree {
        rep.tree = Some(TreeSummary::of(t));
        rep.warnings.extend(t.warnings.iter().cloned());
    }
    let tree_is_udf = tree
        .as_ref()
        .is_some_and(|t| t.kind == crate::tree::FsKind::Udf);
    if let Some(pv) = vd.primary.clone() {
        rep.container = Container::Iso9660;
        let mut bios = false;
        let mut efi = false;
        if let Some(cat) = vd.boot_catalog_lba {
            for p in iso9660::read_boot_platforms(r, cat, size)? {
                match p {
                    BootPlatform::Bios => bios = true,
                    BootPlatform::Efi => efi = true,
                    BootPlatform::Other(_) => {}
                }
            }
        }
        let volume_bytes = pv.volume_blocks * pv.block_size as u64;
        if volume_bytes > size {
            rep.warnings
                .push("ISO volume size exceeds file size: image is truncated".into());
            rep.raw_write_viable = false;
        }
        rep.iso = Some(IsoInfo {
            volume_id: pv.volume_id.clone(),
            volume_bytes,
            bios_boot: bios,
            efi_boot: efi,
        });
        let mut iso = Iso::new(r, pv, size);
        let mut find = |path: &str| -> io::Result<Option<u64>> {
            match &tree {
                Some(t) => Ok(t.find(path).map(|e| e.size)),
                None => Ok(iso.find(path)?.map(|e| e.size)),
            }
        };
        classify_contents(&mut rep, vd.udf, tree_is_udf, &mut find)?;
    } else if vd.udf {
        rep.container = Container::UdfOnly;
        match &tree {
            Some(t) => {
                rep.iso = Some(IsoInfo {
                    volume_id: t.label.clone(),
                    volume_bytes: size,
                    bios_boot: false,
                    efi_boot: false,
                });
                let mut find =
                    |path: &str| -> io::Result<Option<u64>> { Ok(t.find(path).map(|e| e.size)) };
                classify_contents(&mut rep, true, true, &mut find)?;
            }
            None => rep.warnings.push(
                "UDF-only image whose file tree could not be read: contents cannot be classified"
                    .into(),
            ),
        }
    } else if rep.hybrid != HybridKind::None {
        rep.container = Container::RawDisk;
    }

    if let Some(t) = &tree {
        rep.windows_boot_sets = find_windows_boot_sets(t);
        rep.grub_cfg_count = t
            .files()
            .filter(|e| {
                let l = e.path.to_lowercase();
                l.starts_with("boot/grub/") && l.ends_with(".cfg")
            })
            .count()
            .min(u32::MAX as usize) as u32;
        let in_boot_set = |p: &str| {
            rep.windows_boot_sets
                .iter()
                .any(|s| s.wims.iter().any(|w| w == p))
        };
        let wanted: Vec<&crate::tree::TreeEntry> = t
            .files()
            .filter(|e| {
                let l = e.path.to_lowercase();
                is_wim_name(&l) && (l.starts_with("sources/") || in_boot_set(&e.path))
            })
            .take(MAX_WIM_HEADERS)
            .collect();
        for e in wanted {
            let m = read_wim_meta(r, e);
            rep.wim.push(m);
        }
    }

    if rep.container == Container::Iso9660 && rep.hybrid == HybridKind::None {
        rep.raw_write_viable = false;
    }
    if rep.container == Container::UdfOnly || rep.container == Container::Unknown {
        // Without a verified partition table a block copy is not known to be bootable.
        if rep.hybrid == HybridKind::None {
            rep.raw_write_viable = false;
        }
    }
    Ok(rep)
}

const MAX_WIM_HEADERS: usize = 8;

fn is_wim_name(lower: &str) -> bool {
    lower.ends_with(".wim") || lower.ends_with(".esd") || lower.ends_with(".swm")
}

/// Finds directories that hold bootmgr together with a BCD and/or boot.sdi. File names only.
fn find_windows_boot_sets(t: &crate::tree::Tree) -> Vec<WindowsBootSet> {
    use std::collections::BTreeMap;
    let mut by_dir: BTreeMap<String, WindowsBootSet> = BTreeMap::new();
    for e in t.files() {
        let (dir, name) = match e.path.rfind('/') {
            Some(i) => (&e.path[..i], &e.path[i + 1..]),
            None => ("", e.path.as_str()),
        };
        let l = name.to_lowercase();
        let relevant = matches!(l.as_str(), "bootmgr" | "bcd" | "boot.sdi") || is_wim_name(&l);
        if !relevant {
            continue;
        }
        let set = by_dir
            .entry(dir.to_lowercase())
            .or_insert_with(|| WindowsBootSet {
                dir: dir.to_string(),
                bootmgr: false,
                bcd: false,
                boot_sdi: false,
                wims: vec![],
            });
        match l.as_str() {
            "bootmgr" => set.bootmgr = true,
            "bcd" => set.bcd = true,
            "boot.sdi" => set.boot_sdi = true,
            _ => set.wims.push(e.path.clone()),
        }
    }
    by_dir
        .into_values()
        .filter(|s| s.bootmgr && (s.bcd || s.boot_sdi))
        .take(8)
        .collect()
}

/// Reads at most the 208-byte WIM header of one tree file (bounded; never the whole file).
fn read_wim_meta<R: Read + Seek>(r: &mut R, e: &crate::tree::TreeEntry) -> WimMeta {
    const HDR: usize = 208;
    let mut meta = WimMeta {
        path: e.path.clone(),
        size: e.size,
        valid: false,
        part_number: 0,
        total_parts: 0,
        image_count: 0,
        compression: "unknown",
        version: 0,
        boot_index: 0,
    };
    let mut buf = vec![0u8; HDR];
    let mut got = 0usize;
    for ex in &e.extents {
        if got >= HDR {
            break;
        }
        if ex.zero {
            break;
        }
        let take = ((HDR - got) as u64).min(ex.len) as usize;
        if r.seek(SeekFrom::Start(ex.offset)).is_err()
            || r.read_exact(&mut buf[got..got + take]).is_err()
        {
            return meta;
        }
        got += take;
    }
    if got < HDR || &buf[0..8] != b"MSWIM\0\0\0" {
        return meta;
    }
    let u32at = |o: usize| u32::from_le_bytes([buf[o], buf[o + 1], buf[o + 2], buf[o + 3]]);
    let u16at = |o: usize| u16::from_le_bytes([buf[o], buf[o + 1]]);
    if u32at(8) != HDR as u32 {
        return meta;
    }
    let flags = u32at(16);
    meta.valid = true;
    meta.version = u32at(12);
    meta.part_number = u16at(40);
    meta.total_parts = u16at(42);
    meta.image_count = u32at(44);
    meta.boot_index = u32at(120);
    meta.compression = if flags & 0x2 == 0 {
        "none"
    } else if flags & 0x8_0000 != 0 {
        "LZMS"
    } else if flags & 0x4_0000 != 0 {
        "LZX"
    } else if flags & 0x2_0000 != 0 || flags & 0x20_0000 != 0 {
        "XPRESS"
    } else {
        "unknown"
    };
    meta
}

/// Decides OS family, boot architectures and Windows details from the file tree.
fn classify_contents(
    rep: &mut ImageReport,
    has_udf: bool,
    sizes_authoritative: bool,
    find: &mut dyn FnMut(&str) -> io::Result<Option<u64>>,
) -> io::Result<()> {
    for p in PROBE_PATHS {
        if find(p)?.is_some() {
            rep.probes.push((*p).to_string());
        }
    }
    for m in LINUX_MARKERS {
        if find(m)?.is_some() {
            rep.linux_markers.push((*m).to_string());
        }
    }
    for n in ["bootx64.efi", "bootia32.efi", "bootaa64.efi", "bootarm.efi"] {
        if find(&format!("efi/boot/{n}"))?.is_some() {
            if let Some(a) = arch_from_efi_name(n) {
                rep.arch.push(a);
            }
        }
    }
    let has_sources = find("sources")?.is_some();
    let has_bootmgr = find("bootmgr")?.is_some() || find("bootmgr.efi")?.is_some();
    let wim = find("sources/install.wim")?;
    let esd = find("sources/install.esd")?;
    let boot_wim = find("sources/boot.wim")?;
    let install = wim
        .map(|s| ("install.wim".to_string(), s))
        .or(esd.map(|s| ("install.esd".to_string(), s)));
    if has_sources
        && (boot_wim.is_some() || install.is_some())
        && (has_bootmgr || find("efi/microsoft")?.is_some())
    {
        rep.os = OsFamily::Windows;
        let exceeds = install.as_ref().is_some_and(|(_, s)| *s >= FAT32_MAX_FILE);
        // ISO9660 sizes are 32-bit: in a bridge image only the UDF tree can be trusted for big files.
        let uncertain = has_udf && !sizes_authoritative;
        rep.windows = Some(WindowsInfo {
            install_image: install,
            has_bootmgr,
            install_exceeds_fat32: exceeds,
            install_size_uncertain: uncertain,
        });
        if uncertain {
            rep.warnings.push(
                "ISO9660/UDF bridge image whose UDF tree could not be used: sizes of files > 4 GiB may be truncated".into(),
            );
        }
    } else if rep.linux_markers.iter().any(|m| is_distro_marker(m)) {
        rep.os = OsFamily::Linux;
    }
    // Boot-loader files alone (boot/grub, isolinux, syslinux) are listed in `linux_markers` as evidence but
    // never decide the operating system: GRUB and SYSLINUX boot Windows PE, DOS tools and rescue menus too.
    Ok(())
}

/// Facts about the readable file tree that profile selection needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeSummary {
    pub fs: crate::tree::FsKind,
    pub label: String,
    pub files: u64,
    pub dirs: u64,
    pub total_bytes: u64,
    pub largest: Option<(String, u64)>,
}

impl TreeSummary {
    pub fn of(t: &crate::tree::Tree) -> Self {
        TreeSummary {
            fs: t.kind,
            label: t.label.clone(),
            files: t.files().count() as u64,
            dirs: t.entries.iter().filter(|e| e.is_dir).count() as u64,
            total_bytes: t.total_file_bytes(),
            largest: t.largest_file().map(|e| (e.path.clone(), e.size)),
        }
    }
}

#[cfg(test)]
pub(crate) mod testimg {
    //! Synthetic ISO builder used by tests (genuine ISO9660 structures).
    use crate::iso9660::SECTOR;

    pub struct Node {
        pub name: &'static str,
        pub kids: Vec<Node>, // empty => file (size field)
        pub is_dir: bool,
        pub size: u32,
    }
    pub fn dir(name: &'static str, kids: Vec<Node>) -> Node {
        Node {
            name,
            kids,
            is_dir: true,
            size: 0,
        }
    }
    pub fn file(name: &'static str, size: u32) -> Node {
        Node {
            name,
            kids: vec![],
            is_dir: false,
            size,
        }
    }

    fn rec(name: &[u8], extent: u32, size: u32, is_dir: bool) -> Vec<u8> {
        let mut l = 33 + name.len();
        if l % 2 == 1 {
            l += 1;
        }
        let mut r = vec![0u8; l];
        r[0] = l as u8;
        r[2..6].copy_from_slice(&extent.to_le_bytes());
        r[10..14].copy_from_slice(&size.to_le_bytes());
        r[25] = if is_dir { 2 } else { 0 };
        r[32] = name.len() as u8;
        r[33..33 + name.len()].copy_from_slice(name);
        r
    }

    /// Lay out: sectors 0..15 system area (caller may fill), 16 PVD,
    /// 17 boot record (optional), 18 terminator, 19.. boot catalog, then dirs.
    pub fn build_iso(
        root: Vec<Node>,
        boot: Option<(bool, bool)>,
        mbr_hybrid: bool,
        udf: bool,
    ) -> Vec<u8> {
        let mut dirs: Vec<(u32, Vec<u8>)> = vec![];
        let mut next = 22u32; // dir sectors start
        fn lay(
            nodes: &[Node],
            parent: u32,
            me: u32,
            next: &mut u32,
            dirs: &mut Vec<(u32, Vec<u8>)>,
        ) {
            let mut kids: Vec<(Vec<u8>, u32, u32, bool)> = vec![];
            for n in nodes {
                if n.is_dir {
                    let ext = *next;
                    *next += 1;
                    kids.push((n.name.to_ascii_uppercase().into_bytes(), ext, 2048, true));
                    lay(&n.kids, me, ext, next, dirs);
                } else {
                    kids.push((
                        format!("{};1", n.name.to_ascii_uppercase()).into_bytes(),
                        1000,
                        n.size,
                        false,
                    ));
                }
            }
            let mut sec = Vec::new();
            sec.extend(rec(&[0], me, 2048, true));
            sec.extend(rec(&[1], parent, 2048, true));
            for (nm, e, s, d) in kids {
                sec.extend(rec(&nm, e, s, d));
            }
            sec.resize(2048, 0);
            dirs.push((me, sec));
        }
        let root_ext = next;
        next += 1;
        lay(&root, root_ext, root_ext, &mut next, &mut dirs);
        let total_sectors = (next as usize + 4).max(64);
        let mut img = vec![0u8; total_sectors * SECTOR as usize];
        if mbr_hybrid {
            img[446 + 4] = 0x17;
            img[446 + 8..446 + 12].copy_from_slice(&0u32.to_le_bytes());
            let n = (total_sectors * 4) as u32;
            img[446 + 12..446 + 16].copy_from_slice(&n.to_le_bytes());
            img[510] = 0x55;
            img[511] = 0xAA;
        }
        let s16 = 16 * SECTOR as usize;
        img[s16] = 1;
        img[s16 + 1..s16 + 6].copy_from_slice(b"CD001");
        img[s16 + 6] = 1;
        img[s16 + 40..s16 + 72].copy_from_slice(b"TEST_VOLUME                     ");
        img[s16 + 80..s16 + 84].copy_from_slice(&(total_sectors as u32).to_le_bytes());
        img[s16 + 128..s16 + 130].copy_from_slice(&2048u16.to_le_bytes());
        let root_rec = rec(&[0], root_ext, 2048, true);
        img[s16 + 156..s16 + 156 + 34].copy_from_slice(&root_rec[..34]);
        let mut term = 18usize;
        if let Some((bios, efi)) = boot {
            let s = 17 * SECTOR as usize;
            img[s] = 0;
            img[s + 1..s + 6].copy_from_slice(b"CD001");
            img[s + 7..s + 30].copy_from_slice(b"EL TORITO SPECIFICATION");
            img[s + 71..s + 75].copy_from_slice(&19u32.to_le_bytes());
            let c = 19 * SECTOR as usize;
            img[c] = 1;
            img[c + 1] = if bios { 0 } else { 0xEF };
            img[c + 30] = 0x55;
            img[c + 31] = 0xAA;
            img[c + 32] = 0x88;
            if bios && efi {
                img[c + 64] = 0x91;
                img[c + 65] = 0xEF;
                img[c + 66] = 1;
                img[c + 96] = 0x88;
            }
        }
        let st = term * SECTOR as usize;
        img[st] = 255;
        img[st + 1..st + 6].copy_from_slice(b"CD001");
        term += 1;
        if udf {
            let b = term * SECTOR as usize;
            img[b + 1..b + 6].copy_from_slice(b"BEA01");
            let n = (term + 1) * SECTOR as usize;
            img[n + 1..n + 6].copy_from_slice(b"NSR03");
        }
        for (ext, sec) in dirs {
            let o = ext as usize * SECTOR as usize;
            img[o..o + 2048].copy_from_slice(&sec);
        }
        img
    }
}

#[cfg(test)]
mod tests {
    use super::testimg::*;
    use super::*;
    use std::io::Cursor;

    fn inspect(img: Vec<u8>) -> ImageReport {
        inspect_image(&mut Cursor::new(img)).unwrap()
    }

    #[test]
    fn linux_hybrid_iso() {
        let img = build_iso(
            vec![
                dir("isolinux", vec![file("isolinux.bin", 100)]),
                dir("casper", vec![file("vmlinuz", 10)]),
                dir(
                    "efi",
                    vec![dir(
                        "boot",
                        vec![file("bootx64.efi", 5), file("bootaa64.efi", 5)],
                    )],
                ),
            ],
            Some((true, true)),
            true,
            false,
        );
        let r = inspect(img);
        assert_eq!(r.container, Container::Iso9660);
        assert_eq!(r.os, OsFamily::Linux);
        assert_eq!(r.hybrid, HybridKind::Mbr);
        assert!(r.raw_write_viable, "{:?}", r.warnings);
        let iso = r.iso.unwrap();
        assert!(iso.bios_boot && iso.efi_boot);
        assert_eq!(iso.volume_id, "TEST_VOLUME");
        assert!(r.arch.contains(&Arch::X64) && r.arch.contains(&Arch::Arm64));
        assert!(r.linux_markers.contains(&"casper".to_string()));
    }

    #[test]
    fn non_hybrid_iso_is_not_raw_viable() {
        let img = build_iso(
            vec![dir("casper", vec![])],
            Some((true, false)),
            false,
            false,
        );
        let r = inspect(img);
        assert_eq!(r.hybrid, HybridKind::None);
        assert!(!r.raw_write_viable);
        assert_eq!(r.os, OsFamily::Linux);
        // a boot loader folder alone does not identify an operating system (0.4.2)
        let r = inspect(build_iso(
            vec![dir("isolinux", vec![])],
            Some((true, false)),
            false,
            false,
        ));
        assert!(!r.raw_write_viable);
        assert_eq!(r.os, OsFamily::Unknown);
        assert_eq!(r.linux_markers, vec!["isolinux".to_string()]);
    }

    #[test]
    fn windows_iso_large_wim() {
        let img = build_iso(
            vec![
                file("bootmgr", 100),
                dir(
                    "sources",
                    vec![file("install.wim", 0xFFFF_FFFF), file("boot.wim", 100)],
                ),
                dir("efi", vec![dir("boot", vec![file("bootx64.efi", 5)])]),
            ],
            Some((true, true)),
            false,
            true,
        );
        let r = inspect(img);
        assert_eq!(r.os, OsFamily::Windows);
        let w = r.windows.unwrap();
        assert!(w.install_exceeds_fat32);
        assert!(w.install_size_uncertain);
        assert_eq!(w.install_image.unwrap().0, "install.wim");
        assert!(!r.raw_write_viable);
        assert!(r.warnings.iter().any(|w| w.contains("UDF")));
    }

    #[test]
    fn extension_is_irrelevant_garbage_is_unknown() {
        let r = inspect(vec![0x41; 8192]);
        assert_eq!(r.container, Container::Unknown);
        assert_eq!(r.os, OsFamily::Unknown);
        assert!(!r.raw_write_viable);
        let r = inspect(vec![]);
        assert!(r.warnings.iter().any(|w| w.contains("empty")));
    }

    #[test]
    fn truncated_iso_detected() {
        let mut img = build_iso(
            vec![dir("casper", vec![])],
            Some((true, false)),
            true,
            false,
        );
        img.truncate(img.len() - 4096);
        let r = inspect(img);
        // volume size now exceeds file -> not viable
        assert!(!r.raw_write_viable);
        assert!(r.warnings.iter().any(|w| w.contains("truncated")));
    }

    #[test]
    fn raw_disk_with_gpt() {
        let mut img = bootforge_partition::build::gpt_prefix(4096, &[(2048, 4000)]);
        img.resize(4096 * 512, 0);
        let r = inspect(img);
        assert_eq!(r.container, Container::RawDisk);
        assert_eq!(r.hybrid, HybridKind::MbrAndGpt);
        assert!(r.raw_write_viable);
    }

    #[test]
    fn hostile_directory_lengths_do_not_panic() {
        let mut img = build_iso(
            vec![dir("casper", vec![])],
            Some((true, false)),
            true,
            false,
        );
        // corrupt root directory record: length field huge
        let s16 = 16 * 2048;
        img[s16 + 156 + 10..s16 + 156 + 14].copy_from_slice(&u32::MAX.to_le_bytes());
        let r = inspect(img);
        assert_eq!(r.container, Container::Iso9660);
    }
}
