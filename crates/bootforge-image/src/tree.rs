//! A read-only, fully bounded view of the file tree inside an optical image
//! (UDF, Joliet or plain ISO9660). Walking resolves every file to a list of
//! byte extents in the image, so copying a file never needs filesystem-specific
//! code and can be verified against the same extents.

use std::fmt;
use std::io::{self, Read, Seek, SeekFrom};

/// Maximum number of directory entries accepted from one image.
pub const MAX_ENTRIES: usize = 200_000;
/// Maximum directory nesting.
pub const MAX_DEPTH: usize = 64;
/// Maximum size of one directory's data.
pub const MAX_DIR_BYTES: u64 = 16 << 20;
/// Maximum extents recorded for a single file.
pub const MAX_EXTENTS_PER_FILE: usize = 65_536;
/// Maximum extents recorded across the whole tree.
pub const MAX_TOTAL_EXTENTS: usize = 2_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FsKind {
    Udf,
    Joliet,
    Iso9660,
}

impl FsKind {
    pub fn name(self) -> &'static str {
        match self {
            FsKind::Udf => "UDF",
            FsKind::Joliet => "ISO9660+Joliet",
            FsKind::Iso9660 => "ISO9660",
        }
    }
}

/// A contiguous run of file data. `zero` extents read as zeros and occupy no space in the image.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Extent {
    pub offset: u64,
    pub len: u64,
    pub zero: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeEntry {
    /// '/'-separated, no leading slash, validated components only.
    pub path: String,
    pub is_dir: bool,
    pub size: u64,
    pub extents: Vec<Extent>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tree {
    pub kind: FsKind,
    pub label: String,
    /// Sorted by case-insensitive path; every parent precedes its children.
    pub entries: Vec<TreeEntry>,
    /// Things that were intentionally not represented (symlinks, devices, ...).
    pub warnings: Vec<String>,
}

#[derive(Debug)]
pub enum FsError {
    Io(io::Error),
    /// Structure violates the specification or is internally inconsistent.
    Malformed(String),
    /// Valid, but uses a feature this reader does not implement.
    Unsupported(String),
    /// A configured safety bound was exceeded.
    Limit(String),
}

impl fmt::Display for FsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FsError::Io(e) => write!(f, "I/O error: {e}"),
            FsError::Malformed(s) => write!(f, "malformed image: {s}"),
            FsError::Unsupported(s) => write!(f, "unsupported image feature: {s}"),
            FsError::Limit(s) => write!(f, "image exceeds safety limit: {s}"),
        }
    }
}
impl std::error::Error for FsError {}
impl From<io::Error> for FsError {
    fn from(e: io::Error) -> Self {
        FsError::Io(e)
    }
}

pub(crate) fn malformed<T>(s: impl Into<String>) -> Result<T, FsError> {
    Err(FsError::Malformed(s.into()))
}

/// Names that could escape the destination or confuse a target filesystem are rejected, never rewritten.
pub fn validate_component(name: &str) -> Result<(), FsError> {
    if name.is_empty()
        || name == "."
        || name == ".."
        || name
            .chars()
            .any(|c| c == '/' || c == '\\' || c == '\0' || c.is_control())
    {
        return malformed(format!("invalid file name {name:?}"));
    }
    Ok(())
}

impl Tree {
    pub fn find(&self, path: &str) -> Option<&TreeEntry> {
        let want = path.trim_matches('/').to_lowercase();
        self.entries.iter().find(|e| e.path.to_lowercase() == want)
    }

    pub fn files(&self) -> impl Iterator<Item = &TreeEntry> {
        self.entries.iter().filter(|e| !e.is_dir)
    }

    pub fn total_file_bytes(&self) -> u64 {
        self.files().fold(0u64, |a, e| a.saturating_add(e.size))
    }

    pub fn largest_file(&self) -> Option<&TreeEntry> {
        self.files().max_by_key(|e| e.size)
    }

    /// Sorts, then rejects names that collide on a case-insensitive filesystem.
    pub(crate) fn finish(
        kind: FsKind,
        label: String,
        mut entries: Vec<TreeEntry>,
        warnings: Vec<String>,
    ) -> Result<Tree, FsError> {
        entries.sort_by(|a, b| {
            a.path
                .to_lowercase()
                .cmp(&b.path.to_lowercase())
                .then_with(|| a.path.cmp(&b.path))
        });
        for w in entries.windows(2) {
            if w[0].path.eq_ignore_ascii_case(&w[1].path)
                || w[0].path.to_lowercase() == w[1].path.to_lowercase()
            {
                return malformed(format!(
                    "paths {:?} and {:?} differ only by case and cannot coexist on FAT",
                    w[0].path, w[1].path
                ));
            }
        }
        Ok(Tree {
            kind,
            label,
            entries,
            warnings,
        })
    }
}

/// Streams a file's bytes (in order) to `sink`, in chunks of at most `buf.len()`.
/// Fails if the extents do not cover exactly `entry.size` bytes.
pub fn read_entry<R: Read + Seek>(
    r: &mut R,
    entry: &TreeEntry,
    buf: &mut [u8],
    sink: &mut dyn FnMut(&[u8]) -> io::Result<()>,
) -> io::Result<()> {
    assert!(!buf.is_empty());
    let mut remaining = entry.size;
    for ex in &entry.extents {
        if remaining == 0 {
            break;
        }
        let mut left = ex.len.min(remaining);
        remaining -= left;
        if !ex.zero {
            r.seek(SeekFrom::Start(ex.offset))?;
        }
        while left > 0 {
            let n = (buf.len() as u64).min(left) as usize;
            if ex.zero {
                buf[..n].fill(0);
            } else {
                r.read_exact(&mut buf[..n])?;
            }
            sink(&buf[..n])?;
            left -= n as u64;
        }
    }
    if remaining != 0 {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            format!(
                "{}: extents cover fewer bytes than the file size",
                entry.path
            ),
        ));
    }
    Ok(())
}

/// Opens the best available file tree: UDF if the image carries one, else Joliet, else
/// plain ISO9660. A UDF structure that cannot be parsed is an error, not a silent
/// fall back to the (possibly truncated) ISO9660 view.
pub fn open_tree<R: Read + Seek>(r: &mut R, image_len: u64) -> Result<Tree, FsError> {
    let descs = crate::iso9660::read_descriptors(r, image_len)?;
    if descs.udf {
        return crate::udf::open(r, image_len);
    }
    if let Some(j) = &descs.joliet {
        return crate::isofs::walk(r, image_len, j, true);
    }
    if let Some(p) = &descs.primary {
        return crate::isofs::walk(r, image_len, p, false);
    }
    Err(FsError::Unsupported(
        "no UDF or ISO9660 filesystem found".into(),
    ))
}
