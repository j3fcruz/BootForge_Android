//! Short (8.3) and long (VFAT) name generation.

use crate::FatError;

pub const LFN_MAX_UNITS: usize = 255;

fn sfn_char_ok(c: u8) -> bool {
    c.is_ascii_uppercase() || c.is_ascii_digit() || b"!#$%&'()-@^_`{}~".contains(&c)
}

/// Checksum stored in every long-name entry of a file.
pub fn short_checksum(name: &[u8; 11]) -> u8 {
    let mut sum: u8 = 0;
    for &b in name {
        sum = (sum >> 1).wrapping_add((sum & 1) << 7).wrapping_add(b);
    }
    sum
}

/// Validates a long name and returns it as UTF-16.
pub fn long_name_units(name: &str) -> Result<Vec<u16>, FatError> {
    let bad = |why: &str| FatError::InvalidName(format!("{name:?}: {why}"));
    if name.is_empty() {
        return Err(bad("empty"));
    }
    if name.starts_with(' ') || name.ends_with(' ') || name.ends_with('.') {
        return Err(bad("leading/trailing space or trailing dot"));
    }
    if name == "." || name == ".." {
        return Err(bad("reserved"));
    }
    if name
        .chars()
        .any(|c| c.is_control() || "\"*/:<>?\\|".contains(c))
    {
        return Err(bad("contains a character FAT forbids"));
    }
    let units: Vec<u16> = name.encode_utf16().collect();
    if units.len() > LFN_MAX_UNITS {
        return Err(bad("longer than 255 UTF-16 units"));
    }
    Ok(units)
}

/// Returns (short name, needs_long_entries). `taken` reports short names already in the directory.
pub fn make_short(
    name: &str,
    taken: &dyn Fn(&[u8; 11]) -> bool,
) -> Result<([u8; 11], bool), FatError> {
    let upper = name.to_uppercase();
    let (stem, ext) = match upper.rfind('.') {
        Some(i) if i > 0 => (&upper[..i], &upper[i + 1..]),
        _ => (upper.as_str(), ""),
    };
    let lossless = !stem.contains('.')
        && !stem.is_empty()
        && stem.len() <= 8
        && ext.len() <= 3
        && stem.bytes().chain(ext.bytes()).all(sfn_char_ok)
        && upper.is_ascii();
    let pad = |s: &str, n: usize| -> Vec<u8> {
        let mut v = s.as_bytes().to_vec();
        v.resize(n, b' ');
        v
    };
    if lossless {
        let mut out = [b' '; 11];
        out[..8].copy_from_slice(&pad(stem, 8));
        out[8..].copy_from_slice(&pad(ext, 3));
        if taken(&out) {
            return Err(FatError::InvalidName(format!(
                "{name:?}: short name already used in this directory"
            )));
        }
        // Needs long entries only if the original differs from the uppercase short form.
        return Ok((out, name != upper));
    }
    // Lossy: sanitise, then add a ~N tail.
    let sanitise = |s: &str| -> String {
        s.chars()
            .filter(|c| *c != ' ' && *c != '.')
            .map(|c| {
                if c.is_ascii() && sfn_char_ok(c as u8) {
                    c
                } else {
                    '_'
                }
            })
            .collect()
    };
    let base = sanitise(stem.trim_start_matches('.'));
    let base = if base.is_empty() {
        "_".to_string()
    } else {
        base
    };
    let ext3: String = sanitise(ext).chars().take(3).collect();
    for n in 1..=999_999u32 {
        let tail = format!("~{n}");
        let keep = 8usize.saturating_sub(tail.len());
        let b: String = base.chars().take(keep).collect();
        let mut out = [b' '; 11];
        out[..8].copy_from_slice(&pad(&format!("{b}{tail}"), 8));
        out[8..].copy_from_slice(&pad(&ext3, 3));
        if !taken(&out) {
            return Ok((out, true));
        }
    }
    Err(FatError::Full(format!("no free short name for {name:?}")))
}

/// Long-name directory entries in on-disk order (last fragment first).
pub fn lfn_entries(units: &[u16], checksum: u8) -> Vec<[u8; 32]> {
    let frags = units.len().div_ceil(13);
    let mut out = Vec::with_capacity(frags);
    for seq in (1..=frags).rev() {
        let mut e = [0u8; 32];
        e[0] = seq as u8 | if seq == frags { 0x40 } else { 0 };
        e[11] = 0x0F;
        e[13] = checksum;
        let base = (seq - 1) * 13;
        for i in 0..13 {
            let u: u16 = match (base + i).cmp(&units.len()) {
                std::cmp::Ordering::Less => units[base + i],
                std::cmp::Ordering::Equal => 0x0000,
                std::cmp::Ordering::Greater => 0xFFFF,
            };
            let off = match i {
                0..=4 => 1 + i * 2,
                5..=10 => 14 + (i - 5) * 2,
                _ => 28 + (i - 11) * 2,
            };
            e[off..off + 2].copy_from_slice(&u.to_le_bytes());
        }
        out.push(e);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn none(_: &[u8; 11]) -> bool {
        false
    }
    fn s(n: &str) -> String {
        let (b, lfn) = make_short(n, &none).unwrap();
        format!("{}|{}", String::from_utf8_lossy(&b), lfn)
    }

    #[test]
    fn short_name_rules() {
        assert_eq!(s("BOOTMGR"), "BOOTMGR    |false");
        assert_eq!(s("bootmgr"), "BOOTMGR    |true");
        assert_eq!(s("bootx64.efi"), "BOOTX64 EFI|true");
        assert_eq!(s("BCD"), "BCD        |false");
        assert_eq!(s("install.wim"), "INSTALL WIM|true");
        assert_eq!(s("boot.wim"), "BOOT    WIM|true");
        assert_eq!(s("setup.exe"), "SETUP   EXE|true");
        assert_eq!(s("A Long Name.txt"), "ALONGN~1TXT|true");
        assert_eq!(s("file_0001_with_a_longer_name.dat"), "FILE_0~1DAT|true");
        assert_eq!(s("archive.tar.gz"), "ARCHIV~1GZ |true");
        assert_eq!(s(".hidden"), "HIDDEN~1   |true");
        assert_eq!(s("\u{fc}ber.txt"), "_BER~1  TXT|true");
    }

    #[test]
    fn collisions_get_numeric_tails() {
        let used = std::cell::RefCell::new(std::collections::HashSet::new());
        let mut names = vec![];
        for _ in 0..12 {
            let (n, _) =
                make_short("a very long file name.txt", &|c| used.borrow().contains(c)).unwrap();
            used.borrow_mut().insert(n);
            names.push(String::from_utf8_lossy(&n).to_string());
        }
        assert_eq!(names[0], "AVERYL~1TXT");
        assert_eq!(names[9], "AVERY~10TXT");
        let unique: std::collections::HashSet<_> = names.iter().collect();
        assert_eq!(unique.len(), 12);
    }

    #[test]
    fn lfn_checksum_known_vector() {
        // Values computed independently (Python) from the rotate-right-and-add algorithm in the
        // Microsoft FAT specification.
        assert_eq!(short_checksum(b"FOO     BAR"), 0x53);
        assert_eq!(short_checksum(b"BOOTMGR    "), 0xee);
        assert_eq!(short_checksum(b"INSTALL WIM"), 0xdc);
    }

    #[test]
    fn lfn_entries_layout() {
        let units: Vec<u16> = "A Long Name with Spaces.txt".encode_utf16().collect();
        let es = lfn_entries(&units, 0x5A);
        assert_eq!(es.len(), 3);
        assert_eq!(es[0][0], 0x43); // last fragment first, with the 0x40 flag, sequence 3
        assert_eq!(es[1][0], 0x02);
        assert_eq!(es[2][0], 0x01);
        assert!(es.iter().all(|e| e[11] == 0x0F
            && e[13] == 0x5A
            && e[12] == 0
            && e[26] == 0
            && e[27] == 0));
        // Decode back.
        let mut out: Vec<u16> = vec![];
        for e in es.iter().rev() {
            for i in 0..13 {
                let off = match i {
                    0..=4 => 1 + i * 2,
                    5..=10 => 14 + (i - 5) * 2,
                    _ => 28 + (i - 11) * 2,
                };
                out.push(u16::from_le_bytes([e[off], e[off + 1]]));
            }
        }
        let end = out.iter().position(|&u| u == 0).unwrap();
        assert_eq!(
            String::from_utf16(&out[..end]).unwrap(),
            "A Long Name with Spaces.txt"
        );
        assert!(out[end + 1..].iter().all(|&u| u == 0xFFFF));
    }

    #[test]
    fn invalid_long_names_are_rejected() {
        for bad in [
            "",
            " x",
            "x ",
            "x.",
            "a:b",
            "a*b",
            "a?b",
            "a\"b",
            "a<b",
            "a|b",
            "a\\b",
            "tab\there",
        ] {
            assert!(long_name_units(bad).is_err(), "{bad:?}");
        }
        assert!(long_name_units(&"x".repeat(255)).is_ok());
        assert!(long_name_units(&"x".repeat(256)).is_err());
        assert!(long_name_units("emoji \u{1F600}.txt").is_ok());
    }
}
