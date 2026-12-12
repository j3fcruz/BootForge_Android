//! Checks the UDF / Joliet / ISO9660 readers against images produced by an independent
//! writer (pycdlib; see tests/fixtures/gen_fixtures.py).

use bootforge_image::tree::{open_tree, read_entry, FsKind, Tree};
use std::fs::File;
use std::io::{Cursor, Read};

fn payload(n: usize, seed: usize) -> Vec<u8> {
    (0..n).map(|i| ((i * 31 + seed) % 251) as u8).collect()
}

fn load(name: &str) -> Vec<u8> {
    let p = format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    let mut v = Vec::new();
    File::open(&p)
        .unwrap_or_else(|e| panic!("{p}: {e}"))
        .read_to_end(&mut v)
        .unwrap();
    v
}

fn content(tree: &Tree, img: &[u8], path: &str) -> Vec<u8> {
    let e = tree.find(path).unwrap_or_else(|| panic!("missing {path}"));
    assert!(!e.is_dir);
    let mut out = Vec::new();
    let mut buf = vec![0u8; 4096];
    read_entry(&mut Cursor::new(img), e, &mut buf, &mut |c| {
        out.extend_from_slice(c);
        Ok(())
    })
    .unwrap();
    assert_eq!(out.len() as u64, e.size);
    out
}

const LONG: &str = "A Long Name with Spaces and \u{fc}n\u{ef}code.txt";

fn check_common(t: &Tree, img: &[u8]) {
    assert_eq!(content(t, img, "bootmgr"), b"BM".repeat(100));
    assert_eq!(
        content(t, img, "sources/install.wim"),
        payload(300 * 1024 + 123, 7)
    );
    assert_eq!(content(t, img, "sources/boot.wim"), payload(40000, 3));
    let mut efi = b"MZ".to_vec();
    efi.extend(std::iter::repeat_n(0x90u8, 3000));
    assert_eq!(content(t, img, "efi/boot/bootx64.efi"), efi);
    assert_eq!(content(t, img, "empty.txt"), Vec::<u8>::new());
    // Case-insensitive lookups, as the target filesystem will see them.
    assert!(t.find("SOURCES/Install.WIM").is_some());
    assert!(t.find("sources").unwrap().is_dir);
}

#[test]
fn udf_bridge_image_is_read_through_udf_with_exact_names_sizes_and_contents() {
    let img = load("udf_joliet.iso");
    let t = open_tree(&mut Cursor::new(&img), img.len() as u64).unwrap();
    assert_eq!(t.kind, FsKind::Udf);
    assert_eq!(t.label, "BFTEST");
    check_common(&t, &img);
    assert_eq!(content(&t, &img, &format!("sources/{LONG}")), b"hello");
    // 300 files in a multi-block directory, with long names only UDF/Joliet can carry.
    for i in [0usize, 1, 150, 299] {
        let p = format!("many/file_{i:04}_with_a_longer_name.dat");
        assert_eq!(content(&t, &img, &p), payload(100 + i, i), "{p}");
    }
    assert_eq!(
        t.files().filter(|e| e.path.starts_with("many/")).count(),
        300
    );
    assert!(t.warnings.is_empty(), "{:?}", t.warnings);
    // Parents precede children.
    let mut seen = std::collections::HashSet::new();
    for e in &t.entries {
        if let Some((parent, _)) = e.path.rsplit_once('/') {
            assert!(
                seen.contains(&parent.to_lowercase()),
                "{} before its parent",
                e.path
            );
        }
        seen.insert(e.path.to_lowercase());
    }
}

#[test]
fn joliet_only_image_gives_long_unicode_names() {
    let img = load("joliet_only.iso");
    let t = open_tree(&mut Cursor::new(&img), img.len() as u64).unwrap();
    assert_eq!(t.kind, FsKind::Joliet);
    assert_eq!(t.label, "BFTEST");
    check_common(&t, &img);
    assert_eq!(content(&t, &img, &format!("sources/{LONG}")), b"hello");
    assert_eq!(
        content(&t, &img, "many/file_0299_with_a_longer_name.dat"),
        payload(399, 299)
    );
}

#[test]
fn plain_iso9660_uses_base_names_without_version_suffix() {
    let img = load("plain.iso");
    let t = open_tree(&mut Cursor::new(&img), img.len() as u64).unwrap();
    assert_eq!(t.kind, FsKind::Iso9660);
    assert_eq!(content(&t, &img, "BOOTMGR"), b"BM".repeat(100));
    assert_eq!(
        content(&t, &img, "SOURCES/INSTALL.WIM"),
        payload(300 * 1024 + 123, 7)
    );
    assert_eq!(content(&t, &img, "MANY/F0299.DAT"), payload(399, 299));
}

/// Corrupting metadata must produce errors or different (bounded) trees, never a panic,
/// a hang, or an unbounded allocation.
#[test]
fn random_corruption_never_panics() {
    let base = load("udf_joliet.iso");
    let mut seed: u64 = 0x9E3779B97F4A7C15;
    let mut rnd = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    // Metadata lives in the first ~600 KiB plus the VDS/partition start; hit those regions.
    for _ in 0..400 {
        let mut img = base.clone();
        for _ in 0..(1 + rnd() % 6) {
            let region = if rnd() % 2 == 0 {
                256 * 2048 + (rnd() % (64 * 2048))
            } else {
                16 * 2048 + (rnd() % (24 * 2048))
            };
            let pos = (region as usize) % img.len();
            img[pos] ^= (rnd() % 255 + 1) as u8;
        }
        let len = img.len() as u64;
        let _ = open_tree(&mut Cursor::new(&img), len);
    }
}

#[test]
fn truncated_image_is_an_error_not_a_short_tree() {
    let img = load("udf_joliet.iso");
    for cut in [img.len() - 4096, img.len() / 2, 300 * 2048] {
        let r = open_tree(&mut Cursor::new(&img[..cut]), cut as u64);
        assert!(
            r.is_err(),
            "cut at {cut} must fail, got {:?}",
            r.map(|t| t.entries.len())
        );
    }
}
