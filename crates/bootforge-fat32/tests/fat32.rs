use bootforge_core::{BlockDevice, MemDevice};
use bootforge_fat32::{verify_volume, ExpectedFile, Fat32Writer, FatError};
use bootforge_verify::sha256_bytes;

const START: u64 = 2048;

fn payload(n: usize, seed: usize) -> Vec<u8> {
    (0..n)
        .map(|i| ((i * 131 + seed * 7 + (i >> 8)) % 251) as u8)
        .collect()
}

struct Plan {
    dirs: Vec<String>,
    files: Vec<(String, Vec<u8>)>,
}

fn plan() -> Plan {
    let mut files: Vec<(String, Vec<u8>)> = vec![
        ("bootmgr".into(), payload(400_000, 1)),
        ("sources/install.wim".into(), payload(3_000_123, 2)),
        ("sources/boot.wim".into(), payload(65_536, 3)),
        ("efi/boot/bootx64.efi".into(), payload(1_234, 4)),
        ("efi/microsoft/boot/BCD".into(), payload(262_144, 5)),
        (
            "A Long Name with Spaces and \u{fc}n\u{ef}code.txt".into(),
            b"hello".to_vec(),
        ),
        ("empty.txt".into(), vec![]),
        ("exact-cluster.bin".into(), payload(4096, 6)),
        ("one-over.bin".into(), payload(4097, 7)),
    ];
    for i in 0..300 {
        files.push((
            format!("many/file_{i:04}_with_a_longer_name.dat"),
            payload(10 + i, i),
        ));
    }
    let mut dirs: Vec<String> = vec![];
    for (p, _) in &files {
        let mut cur = String::new();
        let parts: Vec<&str> = p.split('/').collect();
        for c in &parts[..parts.len() - 1] {
            cur = if cur.is_empty() {
                c.to_string()
            } else {
                format!("{cur}/{c}")
            };
            if !dirs.contains(&cur) {
                dirs.push(cur.clone());
            }
        }
    }
    Plan { dirs, files }
}

fn build(dev: &mut MemDevice, sectors: u64, p: &Plan) -> bootforge_fat32::Geometry {
    let mut w = Fat32Writer::format(dev, START, sectors, "bf test", 0xCAFE_F00D).unwrap();
    for d in &p.dirs {
        w.ensure_dir(d).unwrap();
    }
    for (path, data) in &p.files {
        w.write_file(path, data.len() as u64, &mut |sink| {
            // Push in awkward, unaligned pieces to exercise buffering.
            for c in data.chunks(777) {
                sink(c)?;
            }
            Ok(())
        })
        .unwrap();
    }
    w.finish().unwrap().geometry
}

fn expected(p: &Plan) -> Vec<ExpectedFile> {
    p.files
        .iter()
        .map(|(path, d)| ExpectedFile {
            path: path.clone(),
            size: d.len() as u64,
            sha256: sha256_bytes(d),
        })
        .collect()
}

fn label() -> [u8; 11] {
    *b"BF TEST    "
}

fn verify(
    dev: &mut MemDevice,
    sectors: u64,
    p: &Plan,
) -> Result<bootforge_fat32::VerifyReport, FatError> {
    verify_volume(
        dev,
        START,
        sectors,
        &label(),
        &p.dirs,
        &expected(p),
        &|| false,
        &mut |_| {},
    )
}

#[test]
fn formats_writes_and_verifies_on_512_and_4096_byte_sectors() {
    for bs in [512u32, 4096] {
        // 4096-byte clusters need >= 65525 clusters (~268 MB), so the 4Kn case uses a larger volume.
        let (total_bytes, part_bytes): (u64, u64) = if bs == 512 {
            (100 << 20, 90 << 20)
        } else {
            (300 << 20, 280 << 20)
        };
        let mut dev = MemDevice::new(total_bytes as usize, bs);
        let sectors = part_bytes / bs as u64;
        let start_lba = (1u64 << 20) / bs as u64;
        let p = plan();
        let mut w =
            Fat32Writer::format(&mut dev, start_lba, sectors, "bf test", 0xCAFE_F00D).unwrap();
        for d in &p.dirs {
            w.ensure_dir(d).unwrap();
        }
        for (path, data) in &p.files {
            w.write_file(path, data.len() as u64, &mut |s| {
                for c in data.chunks(777) {
                    s(c)?;
                }
                Ok(())
            })
            .unwrap();
        }
        let sum = w.finish().unwrap();
        assert_eq!(sum.files, p.files.len() as u64);
        let r = verify_volume(
            &mut dev,
            start_lba,
            sectors,
            &label(),
            &p.dirs,
            &expected(&p),
            &|| false,
            &mut |_| {},
        )
        .unwrap_or_else(|e| panic!("bs {bs}: {e}"));
        assert_eq!(r.files, p.files.len() as u64);
        assert_eq!(
            r.bytes_verified,
            p.files.iter().map(|(_, d)| d.len() as u64).sum::<u64>()
        );
        assert!(r.checks.len() >= 5);
    }
}

#[test]
fn verification_catches_every_kind_of_damage() {
    let p = plan();
    let sectors = (90u64 << 20) / 512;
    let mut base = MemDevice::new(100 << 20, 512);
    let g = build(&mut base, sectors, &p);
    verify(&mut base, sectors, &p).unwrap();
    let snapshot = base.data.clone();
    let reload = |dev: &mut MemDevice| dev.data.copy_from_slice(&snapshot);
    let at = |sector: u64| ((START + sector) * 512) as usize;

    // 1. A flipped bit inside a file's data.
    let mut dev = MemDevice::new(100 << 20, 512);
    dev.data.copy_from_slice(&snapshot);
    let data_off = at(g.data_start()) + 200_000;
    dev.data[data_off] ^= 0x01;
    assert!(matches!(
        verify(&mut dev, sectors, &p),
        Err(FatError::Mismatch(_) | FatError::Corrupt(_))
    ));

    // 2. Differing FAT copies.
    reload(&mut dev);
    dev.data[at(g.fat_start() + g.fat_sectors as u64) + 20] ^= 0xFF;
    assert!(
        matches!(verify(&mut dev, sectors, &p), Err(FatError::Corrupt(m)) if m.contains("FAT"))
    );

    // 3. Boot sector damaged / backup differs.
    reload(&mut dev);
    dev.data[at(6) + 40] ^= 0x01;
    assert!(
        matches!(verify(&mut dev, sectors, &p), Err(FatError::Corrupt(m)) if m.contains("backup"))
    );
    reload(&mut dev);
    dev.data[at(0) + 510] = 0;
    assert!(matches!(
        verify(&mut dev, sectors, &p),
        Err(FatError::Corrupt(_))
    ));

    // 4. FSInfo free count wrong (backup updated too so only the count check can catch it).
    reload(&mut dev);
    for s in [1u64, 7] {
        dev.data[at(s) + 488] ^= 0x10;
    }
    assert!(
        matches!(verify(&mut dev, sectors, &p), Err(FatError::Corrupt(m)) if m.contains("FSInfo"))
    );

    // 5. The plan expects something that is not there, or the volume has something unplanned.
    reload(&mut dev);
    let mut more = plan();
    more.files.push(("extra.txt".into(), b"x".to_vec()));
    assert!(
        matches!(verify(&mut dev, sectors, &more), Err(FatError::Mismatch(m)) if m.contains("extra"))
    );
    let mut fewer = plan();
    fewer.files.pop();
    fewer.files.pop();
    assert!(
        matches!(verify(&mut dev, sectors, &fewer), Err(FatError::Mismatch(m)) if m.contains("unexpected"))
    );

    // 6. Wrong expected hash.
    let mut wrong = expected(&p);
    wrong[0].sha256 = "00".repeat(32);
    let r = verify_volume(
        &mut dev,
        START,
        sectors,
        &label(),
        &p.dirs,
        &wrong,
        &|| false,
        &mut |_| {},
    );
    assert!(matches!(r, Err(FatError::Mismatch(m)) if m.contains("contents differ")));

    // 7. Cancellation is honoured.
    let r = verify_volume(
        &mut dev,
        START,
        sectors,
        &label(),
        &p.dirs,
        &expected(&p),
        &|| true,
        &mut |_| {},
    );
    assert!(matches!(r, Err(FatError::Cancelled)));

    // 8. A damaged directory cluster (long-name checksum).
    reload(&mut dev);
    let root = at(g.cluster_sector(2));
    // find the first long-name entry in the root directory and corrupt its checksum byte
    let mut hit = false;
    for e in 0..64 {
        let o = root + e * 32;
        if dev.data[o + 11] == 0x0F {
            dev.data[o + 13] ^= 0x55;
            hit = true;
            break;
        }
    }
    assert!(hit, "root directory should contain long-name entries");
    assert!(
        matches!(verify(&mut dev, sectors, &p), Err(FatError::Corrupt(m)) if m.contains("long-name"))
    );
}

#[test]
fn invalid_requests_are_refused_without_corrupting_the_volume() {
    let sectors = (64u64 << 20) / 512;
    let mut dev = MemDevice::new(70 << 20, 512);
    let mut w = Fat32Writer::format(&mut dev, START, sectors, "X", 1).unwrap();
    // 4 GiB cannot be stored.
    let e = w
        .write_file("huge.bin", 1 << 32, &mut |_| Ok(()))
        .unwrap_err();
    assert!(matches!(e, FatError::TooSmall(_)));
    // Wrong amount of data.
    w.write_file("short.bin", 10, &mut |s| s(&[1; 9]))
        .unwrap_err();
    assert!(w.write_file("big.bin", 10, &mut |s| s(&[1; 11])).is_err());
    // Names FAT cannot represent / duplicates.
    assert!(matches!(
        w.write_file("bad:name.txt", 0, &mut |_| Ok(())),
        Err(FatError::InvalidName(_))
    ));
    w.write_file("dup.txt", 1, &mut |s| s(b"a")).unwrap();
    assert!(matches!(
        w.write_file("DUP.TXT", 1, &mut |s| s(b"b")),
        Err(FatError::InvalidName(_))
    ));
    // Volume full.
    let mut dev2 = MemDevice::new(70 << 20, 512);
    let mut w2 = Fat32Writer::format(&mut dev2, START, sectors, "X", 1).unwrap();
    let too_big = w2.free_bytes() + 1;
    assert!(matches!(
        w2.write_file("fill.bin", too_big.min(0xFFFF_FFFF), &mut |_| Ok(())),
        Err(FatError::Full(_))
    ));
}

#[test]
fn output_is_deterministic() {
    let p = plan();
    let sectors = (90u64 << 20) / 512;
    let mut a = MemDevice::new(100 << 20, 512);
    let mut b = MemDevice::new(100 << 20, 512);
    build(&mut a, sectors, &p);
    build(&mut b, sectors, &p);
    assert!(
        a.data == b.data,
        "same input must give byte-identical media"
    );
}

#[test]
fn directories_can_grow_past_one_cluster_and_partition_too_small_is_refused() {
    let sectors = (64u64 << 20) / 512;
    let mut dev = MemDevice::new(70 << 20, 512);
    let mut w = Fat32Writer::format(&mut dev, START, sectors, "GROW", 2).unwrap();
    let cluster = w.geometry().cluster_bytes();
    // 600 long-named empty files need far more than one cluster of directory entries.
    let mut names = vec![];
    for i in 0..600 {
        let n = format!("a_rather_long_file_name_number_{i:05}.txt");
        w.write_file(&n, 0, &mut |_| Ok(())).unwrap();
        names.push(n);
    }
    w.finish().unwrap();
    assert!(600 * 3 * 32 > cluster as usize);
    let dirs: Vec<String> = vec![];
    let files: Vec<ExpectedFile> = names
        .iter()
        .map(|n| ExpectedFile {
            path: n.clone(),
            size: 0,
            sha256: sha256_bytes(b""),
        })
        .collect();
    let r = verify_volume(
        &mut dev,
        START,
        sectors,
        b"GROW       ",
        &dirs,
        &files,
        &|| false,
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(r.files, 600);

    let mut tiny = MemDevice::new(20 << 20, 512);
    assert!(matches!(
        Fat32Writer::format(&mut tiny, START, (16u64 << 20) / 512, "T", 0),
        Err(FatError::TooSmall(_))
    ));
    // Partition running off the end of the device.
    assert!(Fat32Writer::format(&mut tiny, START, 1 << 40, "T", 0).is_err());
    let _ = tiny.capacity_bytes();
}

/// When BF_FAT_DUMP is set, writes the image so an independent FAT reader can check it.
#[test]
fn dump_for_independent_reader() {
    let Ok(path) = std::env::var("BF_FAT_DUMP") else {
        return;
    };
    let p = plan();
    let sectors = (90u64 << 20) / 512;
    let mut dev = MemDevice::new(100 << 20, 512);
    build(&mut dev, sectors, &p);
    let part = &dev.data[(START * 512) as usize..((START + sectors) * 512) as usize];
    std::fs::write(&path, part).unwrap();
    let manifest: Vec<String> = p
        .files
        .iter()
        .map(|(n, d)| format!("{}\t{}", n, bootforge_verify::sha256_bytes(d)))
        .collect();
    std::fs::write(format!("{path}.manifest"), manifest.join("\n")).unwrap();
}
