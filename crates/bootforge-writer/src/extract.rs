//! File-extraction media creation: a new GPT with one EFI System Partition holding a FAT32
//! volume, populated from the file tree of an ISO9660/Joliet/UDF image.
//!
//! This is the method used for Windows installation media (UEFI boot) and for explicitly
//! allow-listed Linux profiles. It is **UEFI-only**: no legacy BIOS boot code is written, and
//! whether a given machine boots the result has not been established by this code.
//!
//! Order of destructive steps (so an interruption never leaves something that looks complete):
//! 1. clear the first MiB (old partition tables, boot code, filesystem signatures);
//! 2. format FAT32 and copy every file (the volume's boot sector is written last);
//! 3. write the backup GPT;
//! 4. write the primary GPT, and the protective MBR last.
//!
//! Verification re-reads the partition table byte-for-byte and re-parses the FAT32 volume with
//! an independent reader, hashing every file against the SHA-256 computed while copying.

use crate::{ConfirmedWrite, WriteError, WriteErrorKind};
use bootforge_core::{BlockDevice, CancelToken, DeviceError, Phase, Progress, SafetyEngine};
use bootforge_fat32::{
    check_name, choose_geometry, sanitize_label, verify_volume, ExpectedFile, Fat32Writer,
    FatError, Geometry, MAX_PARTITION_BYTES,
};
use bootforge_image::tree::{open_tree, read_entry, Tree};
use bootforge_image::CreationMethod;
use bootforge_partition::{
    aligned_start_lba, build_gpt, parse_gpt, validate_gpt, GptImage, GptPartitionSpec,
    GUID_EFI_SYSTEM,
};
use bootforge_verify::hex;
use sha2::{Digest, Sha256};
use std::cell::RefCell;
use std::collections::HashMap;
use std::io::{self, Read, Seek};
use std::time::Instant;

/// Method identifier bound into confirmation tokens for extraction.
pub const METHOD_EXTRACT: &str = "IsoExtract";

const FAT32_MAX_FILE: u64 = 0xFFFF_FFFF;
/// Bytes cleared at the start of the target before anything else is written.
const CLEAR_HEAD_BYTES: u64 = 1 << 20;

#[derive(Debug, Clone)]
pub struct ExtractOptions {
    pub verify: bool,
    pub buffer_bytes: usize,
}
impl Default for ExtractOptions {
    fn default() -> Self {
        Self {
            verify: true,
            buffer_bytes: 1 << 20,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtractVerification {
    pub files: u64,
    pub directories: u64,
    pub bytes: u64,
    pub checks: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ExtractReport {
    pub image_bytes: u64,
    pub source_filesystem: String,
    pub volume_label: String,
    pub files: u64,
    pub directories: u64,
    pub bytes_copied: u64,
    pub block_size: u32,
    pub partition_first_lba: u64,
    pub partition_sectors: u64,
    pub cluster_bytes: u64,
    pub write_seconds: f64,
    /// `None` when verification was disabled: the media is then UNVERIFIED.
    pub verification: Option<ExtractVerification>,
}

/// The computed disk layout. Pure function of the image tree and the target geometry.
#[derive(Debug, Clone)]
pub struct Layout {
    pub block_size: u32,
    pub total_blocks: u64,
    pub first_lba: u64,
    pub sectors: u64,
    pub geometry: Geometry,
    pub label: String,
    pub disk_guid: [u8; 16],
    pub part_guid: [u8; 16],
    pub volume_id: u32,
    /// Estimated bytes the volume needs for data plus directories.
    pub needed_data_bytes: u64,
}

fn layout_err(s: impl Into<String>) -> WriteErrorKind {
    WriteErrorKind::Layout(s.into())
}

fn guid_from(h: &[u8]) -> [u8; 16] {
    let mut g = [0u8; 16];
    g.copy_from_slice(&h[..16]);
    g[6] = (g[6] & 0x0F) | 0x40; // version 4 layout
    g[8] = (g[8] & 0x3F) | 0x80; // RFC 4122 variant
    g
}

/// Deterministic identifiers: the same image on the same-size drive always yields the same bytes.
fn derive_ids(tree: &Tree, image_size: u64) -> ([u8; 16], [u8; 16], u32) {
    let mut h = Sha256::new();
    h.update(b"bootforge-extract-v1");
    h.update(image_size.to_le_bytes());
    h.update(tree.label.as_bytes());
    for e in &tree.entries {
        h.update(e.path.as_bytes());
        h.update([0, e.is_dir as u8]);
        h.update(e.size.to_le_bytes());
    }
    let d = h.finalize();
    let disk = guid_from(&d[..16]);
    let mut h2 = Sha256::new();
    h2.update(b"bootforge-extract-v1-partition");
    h2.update(d);
    let d2 = h2.finalize();
    let part = guid_from(&d2[..16]);
    let vol = u32::from_le_bytes([d2[16], d2[17], d2[18], d2[19]]);
    (disk, part, vol)
}

/// Estimates directory storage: one 32-byte entry per name plus its long-name entries, with slack
/// for the short-name entry and `~N` tails, rounded up to whole clusters per directory.
fn estimate_dir_bytes(tree: &Tree, cluster: u64) -> u64 {
    let mut per_dir: HashMap<&str, u64> = HashMap::new();
    for e in &tree.entries {
        let (parent, name) = e.path.rsplit_once('/').unwrap_or(("", e.path.as_str()));
        let units = name.encode_utf16().count() as u64;
        *per_dir.entry(parent).or_default() += 32 * (2 + units.div_ceil(13));
    }
    // every directory also carries "." and ".." (and the root a label entry)
    let mut total = cluster; // root slack
    for e in tree.entries.iter().filter(|e| e.is_dir) {
        let n = per_dir.get(e.path.as_str()).copied().unwrap_or(0) + 64;
        total += n.div_ceil(cluster) * cluster;
    }
    let root = per_dir.get("").copied().unwrap_or(0) + 32;
    total + root.div_ceil(cluster) * cluster
}

/// Plans the layout without touching the device. Every refusal that can be known in advance is
/// raised here, before any byte is written.
pub fn plan_layout(
    tree: &Tree,
    image_size: u64,
    total_blocks: u64,
    block_size: u32,
) -> Result<Layout, WriteErrorKind> {
    for e in &tree.entries {
        for comp in e.path.split('/') {
            check_name(comp).map_err(|err| layout_err(format!("{:?}: {err}", e.path)))?;
        }
        if !e.is_dir && e.size >= FAT32_MAX_FILE {
            return Err(layout_err(format!(
                "{:?} is {} bytes; FAT32 cannot hold a file of 4 GiB or more. Splitting a Windows image (install.wim) \
                 needs the wimlib library, which this build does not include, and NTFS/UEFI:NTFS boot media is not implemented",
                e.path, e.size
            )));
        }
    }
    let bs = block_size as u64;
    let probe =
        build_gpt(total_blocks, block_size, [1; 16], &[]).map_err(|e| layout_err(e.to_string()))?;
    let first_lba = aligned_start_lba(block_size);
    if first_lba < probe.first_usable {
        return Err(layout_err(
            "partition table does not fit before the first partition",
        ));
    }
    let align = (1u64 << 20) / bs;
    let usable_blocks = probe.last_usable + 1 - first_lba;
    let mut sectors = usable_blocks / align * align;
    let max_sectors = MAX_PARTITION_BYTES / bs / align * align;
    sectors = sectors.min(max_sectors);
    if sectors == 0 {
        return Err(layout_err("drive too small for a partition"));
    }
    let geometry = choose_geometry(sectors, block_size).map_err(|e| layout_err(e.to_string()))?;
    let cb = geometry.cluster_bytes();
    let file_bytes: u64 = tree.files().map(|f| f.size.div_ceil(cb) * cb).sum();
    let needed = file_bytes + estimate_dir_bytes(tree, cb);
    if needed > geometry.data_capacity() {
        return Err(WriteErrorKind::TooLarge {
            image: needed,
            capacity: geometry.data_capacity(),
        });
    }
    let (disk_guid, part_guid, volume_id) = derive_ids(tree, image_size);
    let label = String::from_utf8_lossy(&sanitize_label(&tree.label))
        .trim_end()
        .to_string();
    Ok(Layout {
        block_size,
        total_blocks,
        first_lba,
        sectors,
        geometry,
        label,
        disk_guid,
        part_guid,
        volume_id,
        needed_data_bytes: needed,
    })
}

struct Failure {
    kind: WriteErrorKind,
    copied: u64,
    modified: bool,
}

fn map_fat(e: FatError) -> WriteErrorKind {
    match e {
        FatError::Cancelled => WriteErrorKind::Cancelled,
        FatError::Device(DeviceError::Cancelled) => WriteErrorKind::Cancelled,
        FatError::Device(d) => WriteErrorKind::Device(d),
        other => WriteErrorKind::Filesystem(other.to_string()),
    }
}

fn map_fat_verify(e: FatError) -> WriteErrorKind {
    match e {
        FatError::Cancelled => WriteErrorKind::Cancelled,
        FatError::Device(d) => WriteErrorKind::Device(d),
        other => WriteErrorKind::FilesystemVerification(other.to_string()),
    }
}

fn write_blocks_all(
    dev: &mut dyn BlockDevice,
    lba: u64,
    data: &[u8],
    bs: usize,
) -> Result<(), DeviceError> {
    let mut off = 0;
    while off < data.len() {
        let n = dev.write_blocks(lba + (off / bs) as u64, &data[off..])?;
        if n == 0 || n % bs != 0 || n > data.len() - off {
            return Err(DeviceError::Protocol(format!(
                "device accepted {n} of {} bytes",
                data.len() - off
            )));
        }
        off += n;
    }
    Ok(())
}

fn read_blocks_exact(
    dev: &mut dyn BlockDevice,
    lba: u64,
    len: usize,
    bs: usize,
) -> Result<Vec<u8>, DeviceError> {
    let mut v = vec![0u8; len];
    let mut off = 0;
    while off < len {
        let n = dev.read_blocks(lba + (off / bs) as u64, &mut v[off..])?;
        if n == 0 || n % bs != 0 || n > len - off {
            return Err(DeviceError::Protocol(format!(
                "device returned {n} of {} bytes",
                len - off
            )));
        }
        off += n;
    }
    Ok(v)
}

enum Stop {
    Cancel,
    Fat(FatError),
    Source(io::Error),
}

/// Copies every file, returning what must be verified.
#[allow(clippy::too_many_arguments)]
fn format_and_copy<R: Read + Seek>(
    dev: &mut dyn BlockDevice,
    src: &mut R,
    tree: &Tree,
    layout: &Layout,
    chunk: usize,
    cancel: &CancelToken,
    progress: &mut dyn FnMut(Progress),
    copied: &mut u64,
) -> Result<(Vec<ExpectedFile>, Vec<String>), WriteErrorKind> {
    let total: u64 = tree.total_file_bytes();
    let mut w = Fat32Writer::format(
        dev,
        layout.first_lba,
        layout.sectors,
        &layout.label,
        layout.volume_id,
    )
    .map_err(map_fat)?;
    let mut dirs = vec![];
    for d in tree.entries.iter().filter(|e| e.is_dir) {
        w.ensure_dir(&d.path).map_err(map_fat)?;
        dirs.push(d.path.clone());
    }
    let mut expected = Vec::new();
    let mut buf = vec![0u8; chunk];
    for f in tree.files() {
        if cancel.is_cancelled() {
            return Err(WriteErrorKind::Cancelled);
        }
        let mut h = Sha256::new();
        let stop: RefCell<Option<Stop>> = RefCell::new(None);
        let res = w.write_file(&f.path, f.size, &mut |sink| {
            let r = read_entry(src, f, &mut buf, &mut |c| {
                if cancel.is_cancelled() {
                    *stop.borrow_mut() = Some(Stop::Cancel);
                    return Err(io::Error::other("cancelled"));
                }
                h.update(c);
                if let Err(e) = sink(c) {
                    *stop.borrow_mut() = Some(Stop::Fat(e));
                    return Err(io::Error::other("filesystem write failed"));
                }
                *copied += c.len() as u64;
                progress(Progress {
                    phase: Phase::Writing,
                    done_bytes: *copied,
                    total_bytes: total,
                });
                Ok(())
            });
            match r {
                Ok(()) => Ok(()),
                Err(e) => {
                    let mut s = stop.borrow_mut();
                    if s.is_none() {
                        *s = Some(Stop::Source(e));
                    }
                    Err(FatError::Usage("copy interrupted".into()))
                }
            }
        });
        match stop.into_inner() {
            Some(Stop::Cancel) => return Err(WriteErrorKind::Cancelled),
            Some(Stop::Fat(e)) => return Err(map_fat(e)),
            Some(Stop::Source(e)) => return Err(WriteErrorKind::Source(e)),
            None => {}
        }
        res.map_err(map_fat)?;
        expected.push(ExpectedFile {
            path: f.path.clone(),
            size: f.size,
            sha256: hex(&h.finalize()),
        });
    }
    w.finish().map_err(map_fat)?;
    Ok((expected, dirs))
}

fn write_gpt(dev: &mut dyn BlockDevice, g: &GptImage) -> Result<(), DeviceError> {
    let bs = g.block_size as usize;
    // backup first, then the primary table, protective MBR last
    write_blocks_all(dev, g.backup_entries_lba, &g.entries, bs)?;
    write_blocks_all(dev, g.backup_header_lba, &g.backup_header, bs)?;
    dev.flush()?;
    write_blocks_all(dev, g.entries_lba, &g.entries, bs)?;
    write_blocks_all(dev, 1, &g.primary_header, bs)?;
    write_blocks_all(dev, 0, &g.protective_mbr, bs)?;
    dev.flush()
}

fn verify_gpt(
    dev: &mut dyn BlockDevice,
    g: &GptImage,
    layout: &Layout,
) -> Result<(), WriteErrorKind> {
    let bs = g.block_size as usize;
    let bad = |s: String| WriteErrorKind::FilesystemVerification(s);
    let dv = WriteErrorKind::Device;
    let checks: [(&str, u64, &Vec<u8>); 5] = [
        ("protective MBR", 0, &g.protective_mbr),
        ("primary GPT header", 1, &g.primary_header),
        ("primary GPT entries", g.entries_lba, &g.entries),
        ("backup GPT entries", g.backup_entries_lba, &g.entries),
        ("backup GPT header", g.backup_header_lba, &g.backup_header),
    ];
    for (what, lba, want) in checks {
        let got = read_blocks_exact(dev, lba, want.len(), bs).map_err(dv)?;
        if &got != want {
            return Err(bad(format!(
                "{what} read back differently from what was written"
            )));
        }
    }
    let total = dev.capacity_blocks().map_err(dv)?;
    let mut err: Option<DeviceError> = None;
    let parsed = {
        let mut rd = |lba: u64, n: usize| -> Result<Vec<u8>, String> {
            read_blocks_exact(dev, lba, n * bs, bs).map_err(|e| {
                let s = e.to_string();
                err = Some(e);
                s
            })
        };
        parse_gpt(&mut rd, g.block_size, Some(total))
    };
    if let Some(e) = err {
        return Err(dv(e));
    }
    let gpt = parsed.map_err(|e| bad(format!("GPT does not parse after writing: {e}")))?;
    let v = validate_gpt(&gpt);
    if !v.is_ok() {
        return Err(bad(format!(
            "GPT validation failed: {}",
            v.errors.join("; ")
        )));
    }
    match gpt.entries.as_slice() {
        [e] if e.is_esp()
            && e.first_lba == layout.first_lba
            && e.last_lba == layout.first_lba + layout.sectors - 1
            && e.unique_guid == layout.part_guid =>
        {
            Ok(())
        }
        _ => Err(bad(
            "the partition table does not contain exactly the planned EFI System Partition".into(),
        )),
    }
}

/// Read-only: checks that the medium holds exactly what extraction of `src` would have produced.
///
/// The layout, partition table and volume are fully determined by the image and the drive's size, so
/// they are recomputed here and compared with what is on the drive (GPT byte-for-byte, then the FAT32
/// structures and the SHA-256 of every file). Nothing is written. A medium made by another tool, or by
/// a different drive size, will (correctly) not match.
pub fn verify_extracted_media<R: Read + Seek, D: BlockDevice>(
    src: &mut R,
    image_size: u64,
    dev: &mut D,
    buffer_bytes: usize,
    cancel: &CancelToken,
    progress: &mut dyn FnMut(Progress),
) -> Result<ExtractVerification, WriteErrorKind> {
    let tree = open_tree(src, image_size).map_err(|e| {
        WriteErrorKind::UnsupportedMethod(format!("the image's file system could not be read: {e}"))
    })?;
    let bs = dev.logical_block_size().map_err(WriteErrorKind::Device)?;
    let total_blocks = dev.capacity_blocks().map_err(WriteErrorKind::Device)?;
    let layout = plan_layout(&tree, image_size, total_blocks, bs)?;
    let gpt = build_gpt(
        layout.total_blocks,
        layout.block_size,
        layout.disk_guid,
        &[GptPartitionSpec {
            type_guid: GUID_EFI_SYSTEM,
            unique_guid: layout.part_guid,
            first_lba: layout.first_lba,
            last_lba: layout.first_lba + layout.sectors - 1,
            name: "BOOTFORGE".into(),
        }],
    )
    .map_err(|e| layout_err(e.to_string()))?;
    // Hash the source files (what the drive should hold).
    let total = tree.total_file_bytes();
    let mut done = 0u64;
    let mut expected = Vec::new();
    let mut buf = vec![0u8; buffer_bytes.clamp(4096, 16 << 20)];
    for f in tree.files() {
        let mut h = Sha256::new();
        let r = read_entry(src, f, &mut buf, &mut |c| {
            if cancel.is_cancelled() {
                return Err(io::Error::other("cancelled"));
            }
            h.update(c);
            done += c.len() as u64;
            progress(Progress {
                phase: Phase::Preparing,
                done_bytes: done,
                total_bytes: total,
            });
            Ok(())
        });
        if cancel.is_cancelled() {
            return Err(WriteErrorKind::Cancelled);
        }
        r.map_err(WriteErrorKind::Source)?;
        expected.push(ExpectedFile {
            path: f.path.clone(),
            size: f.size,
            sha256: hex(&h.finalize()),
        });
    }
    let dirs: Vec<String> = tree
        .entries
        .iter()
        .filter(|e| e.is_dir)
        .map(|e| e.path.clone())
        .collect();
    verify_gpt(dev, &gpt, &layout)?;
    let mut label = [b' '; 11];
    label.copy_from_slice(&sanitize_label(&layout.label));
    let r = verify_volume(
        dev,
        layout.first_lba,
        layout.sectors,
        &label,
        &dirs,
        &expected,
        &|| cancel.is_cancelled(),
        &mut |d| {
            progress(Progress {
                phase: Phase::Verifying,
                done_bytes: d,
                total_bytes: total,
            })
        },
    )
    .map_err(map_fat_verify)?;
    Ok(ExtractVerification {
        files: r.files,
        directories: r.directories,
        bytes: r.bytes_verified,
        checks: r.checks,
    })
}

/// Executes the extraction on a device that has already passed every safety check.
#[allow(clippy::too_many_arguments)]
fn run<R: Read + Seek>(
    dev: &mut dyn BlockDevice,
    src: &mut R,
    tree: &Tree,
    layout: &Layout,
    image_bytes: u64,
    opts: &ExtractOptions,
    cancel: &CancelToken,
    progress: &mut dyn FnMut(Progress),
) -> Result<ExtractReport, Failure> {
    let started = Instant::now();
    let mut copied = 0u64;
    let bs = layout.block_size as usize;
    let mut modified = false;
    macro_rules! fail {
        ($k:expr) => {
            return Err(Failure {
                kind: $k,
                copied,
                modified,
            })
        };
    }
    let gpt = match build_gpt(
        layout.total_blocks,
        layout.block_size,
        layout.disk_guid,
        &[GptPartitionSpec {
            type_guid: GUID_EFI_SYSTEM,
            unique_guid: layout.part_guid,
            first_lba: layout.first_lba,
            last_lba: layout.first_lba + layout.sectors - 1,
            name: "BOOTFORGE".into(),
        }],
    ) {
        Ok(g) => g,
        Err(e) => fail!(layout_err(e.to_string())),
    };

    if cancel.is_cancelled() {
        fail!(WriteErrorKind::Cancelled);
    }
    // 1. clear the head of the disk
    progress(Progress {
        phase: Phase::Preparing,
        done_bytes: 0,
        total_bytes: tree.total_file_bytes(),
    });
    modified = true;
    let zeros = vec![0u8; CLEAR_HEAD_BYTES as usize / bs * bs];
    if let Err(e) = write_blocks_all(dev, 0, &zeros, bs) {
        fail!(if matches!(e, DeviceError::Cancelled) {
            WriteErrorKind::Cancelled
        } else {
            WriteErrorKind::Device(e)
        });
    }

    // 2. FAT32 + files
    let chunk = (opts.buffer_bytes.clamp(bs, 16 << 20) / bs) * bs;
    let (expected, dirs) =
        match format_and_copy(dev, src, tree, layout, chunk, cancel, progress, &mut copied) {
            Ok(v) => v,
            Err(k) => fail!(k),
        };

    // 3./4. partition table, backup first
    progress(Progress {
        phase: Phase::Flushing,
        done_bytes: copied,
        total_bytes: tree.total_file_bytes(),
    });
    if let Err(e) = write_gpt(dev, &gpt) {
        fail!(WriteErrorKind::Device(e));
    }
    let write_seconds = started.elapsed().as_secs_f64();

    // verification
    let mut verification = None;
    if opts.verify {
        let total = copied;
        progress(Progress {
            phase: Phase::Verifying,
            done_bytes: 0,
            total_bytes: total,
        });
        if let Err(k) = verify_gpt(dev, &gpt, layout) {
            fail!(k);
        }
        let mut label = [b' '; 11];
        let l = sanitize_label(&layout.label);
        label.copy_from_slice(&l);
        match verify_volume(
            dev,
            layout.first_lba,
            layout.sectors,
            &label,
            &dirs,
            &expected,
            &|| cancel.is_cancelled(),
            &mut |done| {
                progress(Progress {
                    phase: Phase::Verifying,
                    done_bytes: done,
                    total_bytes: total,
                })
            },
        ) {
            Ok(r) => {
                verification = Some(ExtractVerification {
                    files: r.files,
                    directories: r.directories,
                    bytes: r.bytes_verified,
                    checks: r.checks,
                })
            }
            Err(e) => fail!(map_fat_verify(e)),
        }
    }
    progress(Progress {
        phase: Phase::Done,
        done_bytes: copied,
        total_bytes: tree.total_file_bytes(),
    });
    Ok(ExtractReport {
        image_bytes,
        source_filesystem: tree.kind.name().to_string(),
        volume_label: layout.label.clone(),
        files: expected.len() as u64,
        directories: dirs.len() as u64,
        bytes_copied: copied,
        block_size: layout.block_size,
        partition_first_lba: layout.first_lba,
        partition_sectors: layout.sectors,
        cluster_bytes: layout.geometry.cluster_bytes(),
        write_seconds,
        verification,
    })
}

/// Safety-checked extraction: the method must be `IsoExtract` and executable, the target must
/// pass policy, the confirmation must match the *current* device identity and this very method,
/// and only one destructive operation may run. Everything that can be refused is refused
/// before the first byte is written.
pub fn create_media_extract<R: Read + Seek, D: BlockDevice>(
    req: &ConfirmedWrite<'_>,
    src: &mut R,
    dev: &mut D,
    opts: &ExtractOptions,
    cancel: &CancelToken,
    progress: &mut dyn FnMut(Progress),
) -> Result<ExtractReport, WriteError> {
    let pre = |e| WriteError::pre(WriteErrorKind::Preflight(e));
    if req.recommendation.method != Some(CreationMethod::IsoExtract)
        || !req.recommendation.executable
    {
        return Err(WriteError::pre(WriteErrorKind::UnsupportedMethod(
            req.recommendation.reasons.join("; "),
        )));
    }
    let image_size = req.report.size_bytes;
    let tree = open_tree(src, image_size).map_err(|e| {
        WriteError::pre(WriteErrorKind::UnsupportedMethod(format!(
            "the image's file system could not be read: {e}"
        )))
    })?;
    let id = dev.device_identity();
    let bs = dev
        .logical_block_size()
        .map_err(|e| WriteError::pre(WriteErrorKind::Device(e)))?;
    let total_blocks = dev
        .capacity_blocks()
        .map_err(|e| WriteError::pre(WriteErrorKind::Device(e)))?;
    let layout = plan_layout(&tree, image_size, total_blocks, bs).map_err(WriteError::pre)?;
    SafetyEngine::validate_target(&id, layout.needed_data_bytes, &req.policy).map_err(pre)?;
    SafetyEngine::revalidate(req.token, &id, req.image_name, image_size, METHOD_EXTRACT)
        .map_err(pre)?;
    let _guard = SafetyEngine::begin_operation(&id.path).map_err(pre)?;
    let id2 = dev.device_identity();
    SafetyEngine::revalidate(req.token, &id2, req.image_name, image_size, METHOD_EXTRACT)
        .map_err(pre)?;
    run(dev, src, &tree, &layout, image_size, opts, cancel, progress).map_err(|f| WriteError {
        kind: f.kind,
        bytes_written: f.copied,
        target_modified: f.modified,
    })
}
