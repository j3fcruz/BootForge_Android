//! Hand-built UDF images for cases real writers cannot cheaply produce: files larger than
//! 4 GiB (as unrecorded extents), allocation-extent continuation, loops and hostile metadata.

use bootforge_image::tree::{open_tree, read_entry, FsError};
use std::io::Cursor;

const B: usize = 2048;
const PART_START: usize = 300; // sector where the partition begins
const PART_LEN: u32 = 200;

fn crc16(data: &[u8]) -> u16 {
    let mut crc: u16 = 0;
    for &b in data {
        crc ^= (b as u16) << 8;
        for _ in 0..8 {
            crc = if crc & 0x8000 != 0 {
                (crc << 1) ^ 0x1021
            } else {
                crc << 1
            };
        }
    }
    crc
}

/// Writes a descriptor tag for a descriptor occupying `len` bytes of `d`.
fn tag(d: &mut [u8], id: u16, loc: u32, len: usize) {
    d[0..2].copy_from_slice(&id.to_le_bytes());
    d[2..4].copy_from_slice(&2u16.to_le_bytes());
    d[6..8].copy_from_slice(&1u16.to_le_bytes());
    let crc = crc16(&d[16..len]);
    d[8..10].copy_from_slice(&crc.to_le_bytes());
    d[10..12].copy_from_slice(&((len - 16) as u16).to_le_bytes());
    d[12..16].copy_from_slice(&loc.to_le_bytes());
    let sum = d[..16]
        .iter()
        .enumerate()
        .filter(|(i, _)| *i != 4)
        .fold(0u8, |a, (_, b)| a.wrapping_add(*b));
    d[4] = sum;
}

struct Img {
    d: Vec<u8>,
}

impl Img {
    fn new(sectors: usize) -> Self {
        Img {
            d: vec![0; sectors * B],
        }
    }
    fn sector(&mut self, s: usize) -> &mut [u8] {
        &mut self.d[s * B..(s + 1) * B]
    }
    fn blk(&mut self, lbn: usize) -> &mut [u8] {
        self.sector(PART_START + lbn)
    }

    /// Anchor + volume descriptors for one Type-1 partition; FSD at partition block 0.
    fn volume(&mut self, map_type: u8) {
        // Volume recognition sequence (ECMA-167 part 2).
        for (sector, id) in [(16usize, b"BEA01"), (17, b"NSR02"), (18, b"TEA01")] {
            let s = self.sector(sector);
            s[1..6].copy_from_slice(id);
            s[6] = 1;
        }
        let s = self.sector(256);
        s[16..20].copy_from_slice(&(4 * B as u32).to_le_bytes());
        s[20..24].copy_from_slice(&257u32.to_le_bytes());
        tag(s, 2, 256, 512);
        // PVD
        let s = self.sector(257);
        s[16..20].copy_from_slice(&1u32.to_le_bytes());
        s[24] = 8;
        s[25..31].copy_from_slice(b"SYNTH1");
        s[24 + 31] = 7;
        tag(s, 1, 257, 512);
        // PD
        let s = self.sector(258);
        s[16..20].copy_from_slice(&2u32.to_le_bytes());
        s[22..24].copy_from_slice(&0u16.to_le_bytes());
        s[188..192].copy_from_slice(&(PART_START as u32).to_le_bytes());
        s[192..196].copy_from_slice(&PART_LEN.to_le_bytes());
        tag(s, 5, 258, 512);
        // LVD
        let s = self.sector(259);
        s[16..20].copy_from_slice(&3u32.to_le_bytes());
        s[212..216].copy_from_slice(&(B as u32).to_le_bytes());
        // FSD long_ad: length 2048, block 0, partition 0
        s[248..252].copy_from_slice(&(B as u32).to_le_bytes());
        s[264..268].copy_from_slice(&(if map_type == 1 { 6u32 } else { 64 }).to_le_bytes());
        s[268..272].copy_from_slice(&1u32.to_le_bytes());
        s[440] = map_type;
        s[441] = if map_type == 1 { 6 } else { 64 };
        s[444..446].copy_from_slice(&0u16.to_le_bytes());
        tag(s, 6, 259, 512);
        let s = self.sector(260);
        tag(s, 8, 260, 512);
    }

    /// FSD (block 0) whose root directory ICB is partition block `root`.
    fn fsd(&mut self, root: u32) {
        let b = self.blk(0);
        b[400..404].copy_from_slice(&(B as u32).to_le_bytes());
        b[404..408].copy_from_slice(&root.to_le_bytes());
        tag(b, 256, 0, 512);
    }

    /// File entry at partition block `lbn`.
    fn fe(&mut self, lbn: usize, ftype: u8, alloc: u16, info_len: u64, ads: &[u8]) {
        let b = self.blk(lbn);
        b[27] = ftype;
        b[34..36].copy_from_slice(&alloc.to_le_bytes());
        b[56..64].copy_from_slice(&info_len.to_le_bytes());
        b[172..176].copy_from_slice(&(ads.len() as u32).to_le_bytes());
        b[176..176 + ads.len()].copy_from_slice(ads);
        tag(b, 261, lbn as u32, 176 + ads.len());
    }
}

fn short_ad(kind: u32, len: u32, pos: u32) -> Vec<u8> {
    let mut v = ((kind << 30) | len).to_le_bytes().to_vec();
    v.extend_from_slice(&pos.to_le_bytes());
    v
}

fn fid(name: &str, dir: bool, icb_lbn: u32) -> Vec<u8> {
    let nm: Vec<u8> = std::iter::once(8u8).chain(name.bytes()).collect();
    let total = (38 + nm.len() + 3) & !3;
    let mut v = vec![0u8; total];
    v[18] = if dir { 2 } else { 0 };
    v[19] = nm.len() as u8;
    v[20..24].copy_from_slice(&(B as u32).to_le_bytes());
    v[24..28].copy_from_slice(&icb_lbn.to_le_bytes());
    v[38..38 + nm.len()].copy_from_slice(&nm);
    tag(&mut v, 257, 0, total);
    v
}

/// Root directory (block 1, data in block 2) listing `entries` = (name, is_dir, icb block).
fn root_dir(img: &mut Img, entries: &[(&str, bool, u32)]) {
    let mut data = Vec::new();
    for (n, d, l) in entries {
        data.extend(fid(n, *d, *l));
    }
    img.blk(2)[..data.len()].copy_from_slice(&data);
    img.fe(
        1,
        4,
        0,
        data.len() as u64,
        &short_ad(0, data.len() as u32, 2),
    );
    img.fsd(1);
}

fn read_all(t: &bootforge_image::tree::Tree, img: &[u8], path: &str) -> Vec<u8> {
    let e = t.find(path).unwrap();
    let mut out = Vec::new();
    let mut buf = vec![0u8; 1 << 16];
    read_entry(&mut Cursor::new(img), e, &mut buf, &mut |c| {
        out.extend_from_slice(c);
        Ok(())
    })
    .unwrap();
    out
}

fn open(img: &Img) -> Result<bootforge_image::tree::Tree, FsError> {
    open_tree(&mut Cursor::new(&img.d), img.d.len() as u64)
}

#[test]
fn file_over_4_gib_is_sized_exactly_and_streams_zeros_for_unrecorded_extents() {
    let mut img = Img::new(PART_START + PART_LEN as usize);
    img.volume(1);
    root_dir(&mut img, &[("big.bin", false, 3)]);
    // 4 GiB + 1 byte as unrecorded extents of at most 2^30 - 2048 bytes (the UDF maximum).
    let size = (4u64 << 30) + 1;
    let mut ads = Vec::new();
    let mut left = size;
    while left > 0 {
        let take = left.min(0x3FFF_F800);
        ads.extend(short_ad(1, take as u32, 0));
        left -= take;
    }
    img.fe(3, 5, 0, size, &ads);
    let t = open(&img).unwrap();
    assert_eq!(t.label, "SYNTH1");
    let e = t.find("big.bin").unwrap();
    assert_eq!(e.size, size);
    assert!(e.extents.iter().all(|x| x.zero));
    let mut total = 0u64;
    let mut buf = vec![0u8; 1 << 20];
    read_entry(&mut Cursor::new(&img.d), e, &mut buf, &mut |c| {
        assert!(c[0] == 0 && c[c.len() - 1] == 0 && c[c.len() / 2] == 0);
        total += c.len() as u64;
        Ok(())
    })
    .unwrap();
    assert_eq!(total, size);
}

#[test]
fn multi_extent_file_with_continuation_descriptor_reads_in_order() {
    let mut img = Img::new(PART_START + PART_LEN as usize);
    img.volume(1);
    root_dir(&mut img, &[("seg.dat", false, 3)]);
    // Data: three 2 KiB blocks stored out of order at partition blocks 20, 10, 11.
    for (lbn, fill) in [(20usize, 0xAAu8), (10, 0xBB), (11, 0xCC)] {
        img.blk(lbn).fill(fill);
    }
    // FE holds one short_ad (block 20) then a continuation (kind 3) to an AED at block 5.
    let mut ads = short_ad(0, B as u32, 20);
    ads.extend(short_ad(3, 16, 5));
    img.fe(3, 5, 0, 3 * B as u64, &ads);
    let mut aed = vec![0u8; 24 + 16];
    aed[20..24].copy_from_slice(&16u32.to_le_bytes());
    aed[24..32].copy_from_slice(&short_ad(0, B as u32, 10));
    aed[32..40].copy_from_slice(&short_ad(0, B as u32, 11));
    let blk = img.blk(5);
    blk[..aed.len()].copy_from_slice(&aed);
    tag(blk, 258, 5, 24 + 16);
    let t = open(&img).unwrap();
    let data = read_all(&t, &img.d, "seg.dat");
    assert_eq!(data.len(), 3 * B);
    assert!(data[..B].iter().all(|&b| b == 0xAA));
    assert!(data[B..2 * B].iter().all(|&b| b == 0xBB));
    assert!(data[2 * B..].iter().all(|&b| b == 0xCC));
}

#[test]
fn embedded_file_data_is_exposed_from_inside_the_entry() {
    let mut img = Img::new(PART_START + PART_LEN as usize);
    img.volume(1);
    root_dir(&mut img, &[("tiny.txt", false, 3)]);
    img.fe(3, 5, 3, 5, b"hello");
    let t = open(&img).unwrap();
    assert_eq!(read_all(&t, &img.d, "tiny.txt"), b"hello");
}

fn err_of(img: &Img) -> FsError {
    open(img).expect_err("must fail")
}

#[test]
fn directory_loop_is_detected() {
    let mut img = Img::new(PART_START + PART_LEN as usize);
    img.volume(1);
    root_dir(&mut img, &[("loop", true, 1)]); // child entry points back at the root ICB
    assert!(matches!(err_of(&img), FsError::Malformed(m) if m.contains("loop")));
}

#[test]
fn hostile_names_are_rejected_not_sanitised() {
    for bad in ["..", ".", "a\\b", "x\u{7}y"] {
        let mut img = Img::new(PART_START + PART_LEN as usize);
        img.volume(1);
        root_dir(&mut img, &[(bad, false, 3)]);
        img.fe(3, 5, 0, 0, &[]);
        assert!(
            matches!(err_of(&img), FsError::Malformed(_)),
            "name {bad:?}"
        );
    }
}

#[test]
fn file_data_beyond_the_image_and_short_allocation_are_errors() {
    let mut img = Img::new(PART_START + PART_LEN as usize);
    img.volume(1);
    root_dir(&mut img, &[("past.bin", false, 3)]);
    // Extent starts at the last partition block but is 1 MiB long: beyond the image end.
    img.fe(3, 5, 0, 1 << 20, &short_ad(0, 1 << 20, PART_LEN - 1));
    assert!(matches!(err_of(&img), FsError::Malformed(m) if m.contains("beyond")));

    let mut img = Img::new(PART_START + PART_LEN as usize);
    img.volume(1);
    root_dir(&mut img, &[("short.bin", false, 3)]);
    // Claims 8 KiB but only describes 2 KiB of data.
    img.fe(3, 5, 0, 8192, &short_ad(0, 2048, 10));
    assert!(matches!(err_of(&img), FsError::Malformed(m) if m.contains("cover")));
}

#[test]
fn oversized_directory_and_unsupported_maps_are_reported_precisely() {
    let mut img = Img::new(PART_START + PART_LEN as usize);
    img.volume(1);
    root_dir(&mut img, &[]);
    img.fe(1, 4, 0, 64 << 20, &short_ad(1, 64 << 20, 0)); // 64 MiB "directory"
    assert!(matches!(err_of(&img), FsError::Limit(_)));

    let mut img = Img::new(PART_START + PART_LEN as usize);
    img.volume(2); // virtual/sparable partition map
    root_dir(&mut img, &[]);
    assert!(matches!(err_of(&img), FsError::Unsupported(_)));
}

#[test]
fn descriptor_corruption_is_caught_by_checksum_and_crc() {
    let mut img = Img::new(PART_START + PART_LEN as usize);
    img.volume(1);
    root_dir(&mut img, &[("a.txt", false, 3)]);
    img.fe(3, 5, 3, 1, b"x");
    assert!(open(&img).is_ok());
    // Flip a payload byte of the root directory's file entry: CRC must fail.
    img.blk(1)[100] ^= 0xFF;
    assert!(matches!(err_of(&img), FsError::Malformed(m) if m.contains("CRC")));
    img.blk(1)[100] ^= 0xFF;
    // Flip a tag byte: checksum must fail.
    img.blk(3)[0] ^= 0x01;
    assert!(matches!(err_of(&img), FsError::Malformed(m) if m.contains("checksum")));
}

/// Writes directory `name`'s entry/data at partition blocks (fe, data) and returns its ICB block.
fn dir_at(img: &mut Img, fe: usize, data_blk: usize, entries: &[(&str, bool, u32)]) -> u32 {
    let mut data = Vec::new();
    for (n, d, l) in entries {
        data.extend(fid(n, *d, *l));
    }
    img.blk(data_blk)[..data.len()].copy_from_slice(&data);
    img.fe(
        fe,
        4,
        0,
        data.len() as u64,
        &short_ad(0, data.len() as u32, data_blk as u32),
    );
    fe as u32
}

fn windows_like_image(install_size: u64) -> Img {
    let mut img = Img::new(PART_START + PART_LEN as usize);
    img.volume(1);
    // /bootmgr, /sources/{boot.wim,install.wim}, /efi/boot/bootx64.efi
    dir_at(
        &mut img,
        10,
        11,
        &[("boot.wim", false, 30), ("install.wim", false, 31)],
    );
    dir_at(&mut img, 12, 13, &[("boot", true, 14)]);
    dir_at(&mut img, 14, 15, &[("bootx64.efi", false, 32)]);
    root_dir(
        &mut img,
        &[
            ("bootmgr", false, 33),
            ("sources", true, 10),
            ("efi", true, 12),
        ],
    );
    img.fe(30, 5, 3, 4, b"BOOT");
    let mut ads = Vec::new();
    let mut left = install_size;
    while left > 0 {
        let take = left.min(0x3FFF_F800);
        ads.extend(short_ad(1, take as u32, 0));
        left -= take;
    }
    img.fe(31, 5, 0, install_size, &ads);
    img.fe(32, 5, 3, 2, b"MZ");
    img.fe(33, 5, 3, 2, b"BM");
    img
}

#[test]
fn udf_only_windows_image_is_classified_with_its_real_install_wim_size() {
    use bootforge_image::{inspect_image, recommend, CreationMethod, OsFamily};
    let big = (5u64 << 30) + 12345;
    let img = windows_like_image(big);
    let rep = inspect_image(&mut Cursor::new(&img.d)).unwrap();
    assert_eq!(rep.os, OsFamily::Windows);
    let w = rep.windows.as_ref().unwrap();
    assert_eq!(w.install_image, Some(("install.wim".to_string(), big)));
    assert!(w.install_exceeds_fat32);
    assert!(
        !w.install_size_uncertain,
        "UDF tree sizes are authoritative"
    );
    let rec = recommend(&rep);
    assert_eq!(rec.method, Some(CreationMethod::IsoExtract));
    assert!(!rec.executable);
    let why = rec.reasons.join(" | ");
    assert!(
        why.contains("install.wim") && why.contains("wimlib"),
        "{why}"
    );
}

#[test]
fn udf_only_windows_image_with_small_wim_is_extractable() {
    use bootforge_image::{inspect_image, recommend, CreationMethod, ProfileId};
    let img = windows_like_image(5000);
    let rep = inspect_image(&mut Cursor::new(&img.d)).unwrap();
    let rec = recommend(&rep);
    assert_eq!(rec.profile, Some(ProfileId::WindowsInstallIso));
    assert_eq!(rec.method, Some(CreationMethod::IsoExtract));
    assert!(rec.executable, "{:?}", rec.reasons);
    assert!(rec
        .reasons
        .iter()
        .any(|r| r.contains("legacy BIOS") && r.contains("not")));
}
