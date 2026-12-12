use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

fn bin() -> Command {
    Command::new(env!("CARGO_BIN_EXE_bootforge"))
}
fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("bf-cli-{}-{name}", std::process::id()));
    let _ = std::fs::remove_file(&d);
    d
}
fn run(args: &[&str]) -> Output {
    bin().args(args).stdin(Stdio::null()).output().unwrap()
}
fn s(o: &[u8]) -> String {
    String::from_utf8_lossy(o).into_owned()
}

/// 4 MiB raw disk image with a valid MBR (bootable FAT partition inside the image).
fn make_disk_image(path: &Path) -> Vec<u8> {
    let mut img: Vec<u8> = (0..4 << 20).map(|i: usize| (i * 17 % 251) as u8).collect();
    img[..512].fill(0);
    img[446] = 0x80;
    img[446 + 4] = 0x0C;
    img[446 + 8..446 + 12].copy_from_slice(&2048u32.to_le_bytes());
    img[446 + 12..446 + 16].copy_from_slice(&4096u32.to_le_bytes());
    img[510] = 0x55;
    img[511] = 0xAA;
    std::fs::write(path, &img).unwrap();
    img
}

#[test]
fn inspect_identifies_by_structure_not_extension() {
    let p = tmp("disk.txt"); // misleading extension
    make_disk_image(&p);
    let o = run(&["inspect", p.to_str().unwrap()]);
    assert!(o.status.success());
    let out = s(&o.stdout);
    assert!(out.contains("RawDisk"), "{out}");
    assert!(out.contains("GenericHybrid"), "{out}");
    let _ = std::fs::remove_file(p);
}

#[test]
fn write_to_file_target_end_to_end() {
    let img = tmp("e2e.img");
    let tgt = tmp("e2e.target");
    let data = make_disk_image(&img);
    let phrase = format!("ERASE {}", tgt.display());
    let o = run(&[
        "write",
        img.to_str().unwrap(),
        tgt.to_str().unwrap(),
        "--file-target",
        "--confirm",
        &phrase,
    ]);
    assert!(o.status.success(), "{}{}", s(&o.stdout), s(&o.stderr));
    let out = s(&o.stdout);
    assert!(out.contains("Verification:  PASSED"), "{out}");
    assert!(out.contains("DESTROYED"));
    let written = std::fs::read(&tgt).unwrap();
    assert_eq!(&written[..data.len()], &data[..]);
    let sha = run(&["sha256", img.to_str().unwrap()]);
    assert!(out.contains(s(&sha.stdout).split_whitespace().next().unwrap()));
    let _ = (std::fs::remove_file(img), std::fs::remove_file(tgt));
}

#[test]
fn wrong_or_missing_confirmation_writes_nothing() {
    let img = tmp("conf.img");
    let tgt = tmp("conf.target");
    make_disk_image(&img);
    std::fs::write(&tgt, vec![0xEEu8; 8 << 20]).unwrap();
    for args in [
        vec![
            "write",
            img.to_str().unwrap(),
            tgt.to_str().unwrap(),
            "--file-target",
            "--confirm",
            "yes",
        ],
        vec![
            "write",
            img.to_str().unwrap(),
            tgt.to_str().unwrap(),
            "--file-target",
        ], // no tty, no --confirm
    ] {
        let o = run(&args);
        assert!(!o.status.success());
        assert!(
            std::fs::read(&tgt).unwrap().iter().all(|&b| b == 0xEE),
            "target must be untouched"
        );
    }
    let _ = (std::fs::remove_file(img), std::fs::remove_file(tgt));
}

#[test]
fn refuses_unclassifiable_image_and_unknown_device() {
    let junk = tmp("junk.iso");
    std::fs::write(&junk, vec![0x41u8; 1 << 20]).unwrap();
    let tgt = tmp("junk.target");
    let o = run(&[
        "write",
        junk.to_str().unwrap(),
        tgt.to_str().unwrap(),
        "--file-target",
        "--confirm",
        "x",
    ]);
    assert!(!o.status.success());
    assert!(s(&o.stderr).contains("cannot be written"));
    assert!(!tgt.exists(), "no target created for a rejected image");

    let img = tmp("dev.img");
    make_disk_image(&img);
    let o = run(&[
        "write",
        img.to_str().unwrap(),
        "/dev/definitely-not-a-disk",
        "--confirm",
        "x",
    ]);
    assert!(!o.status.success());
    assert!(s(&o.stderr).contains("not a known physical disk"));
    let _ = (std::fs::remove_file(junk), std::fs::remove_file(img));
}

#[test]
fn image_larger_than_target_is_rejected() {
    let img = tmp("big.img");
    make_disk_image(&img);
    let tgt = tmp("small.target");
    std::fs::write(&tgt, vec![0u8; 1 << 20]).unwrap();
    let phrase = format!("ERASE {}", tgt.display());
    let o = run(&[
        "write",
        img.to_str().unwrap(),
        tgt.to_str().unwrap(),
        "--file-target",
        "--confirm",
        &phrase,
    ]);
    assert!(!o.status.success());
    assert!(
        s(&o.stderr).contains("target holds only"),
        "{}",
        s(&o.stderr)
    );
    let _ = (std::fs::remove_file(img), std::fs::remove_file(tgt));
}

#[test]
fn bench_reports_each_buffer_size() {
    let img = tmp("bench.img");
    make_disk_image(&img);
    let tgt = tmp("bench.target");
    let o = run(&[
        "bench",
        img.to_str().unwrap(),
        tgt.to_str().unwrap(),
        "--sizes",
        "1,2",
    ]);
    assert!(o.status.success(), "{}", s(&o.stderr));
    let out = s(&o.stdout);
    assert!(out.contains("1 MiB") && out.contains("2 MiB"), "{out}");
    let _ = (std::fs::remove_file(img), std::fs::remove_file(tgt));
}

#[test]
fn windows_style_iso_is_extracted_to_a_file_target_and_verified() {
    let iso = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../bootforge-image/tests/fixtures/udf_joliet.iso");
    let tgt = tmp("extract.target");
    let phrase = format!("ERASE {}", tgt.display());
    let o = run(&[
        "write",
        iso.to_str().unwrap(),
        tgt.to_str().unwrap(),
        "--file-target",
        "--confirm",
        &phrase,
    ]);
    let out = s(&o.stdout);
    assert!(o.status.success(), "{out}{}", s(&o.stderr));
    assert!(out.contains("Extracted:     306 files"), "{out}");
    assert!(out.contains("Verification:  PASSED"), "{out}");
    assert!(out.contains("UEFI boot only"), "{out}");
    let disk = std::fs::read(&tgt).unwrap();
    assert_eq!(&disk[512..520], b"EFI PART");
    let _ = std::fs::remove_file(tgt);

    // a wrong phrase destroys nothing
    let tgt2 = tmp("extract-refused.target");
    let o = run(&[
        "write",
        iso.to_str().unwrap(),
        tgt2.to_str().unwrap(),
        "--file-target",
        "--confirm",
        "ERASE wrong",
    ]);
    assert!(!o.status.success());
    let _ = std::fs::remove_file(tgt2);
}
