//! ISO9660 / Joliet file-tree walker producing the same [`Tree`] as the UDF reader.
//! Rock Ridge names are not interpreted (names come from Joliet when present).

use crate::iso9660::{PrimaryVolume, SECTOR};
use crate::tree::{
    malformed, validate_component, Extent, FsError, FsKind, Tree, TreeEntry, MAX_DEPTH,
    MAX_DIR_BYTES, MAX_ENTRIES, MAX_EXTENTS_PER_FILE,
};
use std::collections::HashSet;
use std::io::{Read, Seek, SeekFrom};

fn le32(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(b[o..o + 4].try_into().unwrap())
}

fn decode_name(raw: &[u8], joliet: bool) -> Result<String, FsError> {
    let mut s = if joliet {
        if !raw.len().is_multiple_of(2) {
            return malformed("odd-length Joliet name");
        }
        let units = raw
            .chunks_exact(2)
            .map(|p| u16::from_be_bytes([p[0], p[1]]));
        char::decode_utf16(units)
            .collect::<Result<String, _>>()
            .map_err(|_| FsError::Malformed("invalid UTF-16 in Joliet name".into()))?
    } else {
        if !raw.is_ascii() {
            return malformed("non-ASCII ISO9660 name");
        }
        String::from_utf8_lossy(raw).into_owned()
    };
    // Strip the ";version" suffix and a trailing dot left by level-1 names.
    if let Some(i) = s.rfind(';') {
        s.truncate(i);
    }
    while s.ends_with('.') && s.len() > 1 && !joliet {
        s.pop();
    }
    Ok(s)
}

struct Rec {
    name: String,
    is_dir: bool,
    extent: u32,
    size: u32,
    multi: bool,
}

fn parse_dir(buf: &[u8], joliet: bool) -> Result<Vec<Rec>, FsError> {
    let mut out = Vec::new();
    let mut p = 0usize;
    while p < buf.len() {
        let l = buf[p] as usize;
        if l == 0 {
            p = (p / SECTOR as usize + 1) * SECTOR as usize; // records never span sectors
            continue;
        }
        if l < 34 || p + l > buf.len() {
            return malformed("bad directory record length");
        }
        let rec = &buf[p..p + l];
        let nlen = rec[32] as usize;
        if 33 + nlen > l {
            return malformed("directory record name overruns the record");
        }
        let raw = &rec[33..33 + nlen];
        if !(nlen == 1 && (raw[0] == 0 || raw[0] == 1)) {
            out.push(Rec {
                name: decode_name(raw, joliet)?,
                is_dir: rec[25] & 2 != 0,
                extent: le32(rec, 2),
                size: le32(rec, 10),
                multi: rec[25] & 0x80 != 0,
            });
        }
        p += l;
    }
    Ok(out)
}

/// Walks a whole ISO9660 (or Joliet) hierarchy rooted at `pv`.
pub fn walk<R: Read + Seek>(
    r: &mut R,
    image_len: u64,
    pv: &PrimaryVolume,
    joliet: bool,
) -> Result<Tree, FsError> {
    let bs = pv.block_size as u64;
    let mut entries: Vec<TreeEntry> = Vec::new();
    let mut seen_dirs: HashSet<u32> = HashSet::new();
    let mut stack: Vec<(String, u32, u32, usize)> =
        vec![(String::new(), pv.root_extent, pv.root_len, 0)];
    seen_dirs.insert(pv.root_extent);
    let mut count = 0usize;
    while let Some((dir_path, extent, len, depth)) = stack.pop() {
        let len = len as u64;
        let start = extent as u64 * bs;
        if len == 0 || len > MAX_DIR_BYTES || start.checked_add(len).is_none_or(|e| e > image_len) {
            return malformed(format!("directory {dir_path:?} has an invalid extent"));
        }
        r.seek(SeekFrom::Start(start))?;
        let mut buf = vec![0u8; len as usize];
        r.read_exact(&mut buf)?;
        let recs = parse_dir(&buf, joliet)?;
        let mut i = 0;
        while i < recs.len() {
            let rec = &recs[i];
            validate_component(&rec.name)?;
            count += 1;
            if count > MAX_ENTRIES {
                return Err(FsError::Limit(format!(
                    "more than {MAX_ENTRIES} directory entries"
                )));
            }
            let path = if dir_path.is_empty() {
                rec.name.clone()
            } else {
                format!("{dir_path}/{}", rec.name)
            };
            if rec.is_dir {
                if depth + 1 > MAX_DEPTH {
                    return Err(FsError::Limit(format!(
                        "directories nested deeper than {MAX_DEPTH}"
                    )));
                }
                if !seen_dirs.insert(rec.extent) {
                    return malformed(format!("directory loop at {path:?}"));
                }
                entries.push(TreeEntry {
                    path: path.clone(),
                    is_dir: true,
                    size: 0,
                    extents: vec![],
                });
                stack.push((path, rec.extent, rec.size, depth + 1));
                i += 1;
                continue;
            }
            // A multi-extent file is a run of records with the same name; the last has the flag clear.
            let mut extents = Vec::new();
            let mut total: u64 = 0;
            let mut j = i;
            loop {
                let part = &recs[j];
                let off = part.extent as u64 * bs;
                let end = off.checked_add(part.size as u64);
                if end.is_none_or(|e| e > image_len) {
                    return malformed(format!("{path:?}: data lies beyond the end of the image"));
                }
                if part.size > 0 {
                    extents.push(Extent {
                        offset: off,
                        len: part.size as u64,
                        zero: false,
                    });
                }
                total += part.size as u64;
                if extents.len() > MAX_EXTENTS_PER_FILE {
                    return Err(FsError::Limit("too many file extents".into()));
                }
                if !part.multi {
                    break;
                }
                j += 1;
                if j >= recs.len() || recs[j].name != rec.name {
                    return malformed(format!("{path:?}: multi-extent record chain is incomplete"));
                }
            }
            entries.push(TreeEntry {
                path,
                is_dir: false,
                size: total,
                extents,
            });
            i = j + 1;
        }
    }
    let label = pv.volume_id.clone();
    Tree::finish(
        if joliet {
            FsKind::Joliet
        } else {
            FsKind::Iso9660
        },
        label,
        entries,
        vec![],
    )
}
