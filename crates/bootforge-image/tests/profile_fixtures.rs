use bootforge_image::tree::FsKind;
use bootforge_image::{inspect_image, recommend, CreationMethod, OsFamily, ProfileId};
use std::fs::File;
use std::io::Read;

fn report(name: &str) -> bootforge_image::ImageReport {
    let p = format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    let mut v = Vec::new();
    File::open(p).unwrap().read_to_end(&mut v).unwrap();
    inspect_image(&mut std::io::Cursor::new(v)).unwrap()
}

#[test]
fn windows_style_bridge_image_gets_the_extraction_profile_not_raw_write() {
    let r = report("udf_joliet.iso");
    assert_eq!(r.os, OsFamily::Windows);
    let w = r.windows.as_ref().unwrap();
    assert_eq!(
        w.install_image,
        Some(("install.wim".into(), 300 * 1024 + 123))
    );
    assert!(!w.install_size_uncertain && !w.install_exceeds_fat32);
    let t = r.tree.as_ref().unwrap();
    assert_eq!(t.fs, FsKind::Udf);
    assert_eq!(t.label, "BFTEST");
    let rec = recommend(&r);
    assert_eq!(rec.profile, Some(ProfileId::WindowsInstallIso));
    assert_eq!(rec.method, Some(CreationMethod::IsoExtract));
    assert!(rec.executable, "{:?}", rec.reasons);
}

#[test]
fn joliet_only_windows_image_is_also_extractable() {
    let r = report("joliet_only.iso");
    assert_eq!(r.tree.as_ref().unwrap().fs, FsKind::Joliet);
    assert!(recommend(&r).executable);
}

#[test]
fn real_fixture_images_classify_from_their_parsed_tree() {
    use bootforge_image::{classify, Confidence, MediaClass};
    let r = report("udf_joliet.iso");
    let c = classify(&r, &recommend(&r));
    assert_eq!(c.class, MediaClass::WindowsInstaller);
    // the fixture's install.wim is random payload, not a real WIM: it must be reported as such, not trusted
    assert!(r.wim.iter().all(|w| !w.valid), "{:?}", r.wim);
    assert!(
        c.limitations.iter().any(|l| l.contains("valid WIM header")),
        "{:?}",
        c.limitations
    );
    assert!(
        c.evidence
            .iter()
            .any(|e| e.contains("volume label: BFTEST")),
        "{:?}",
        c.evidence
    );
    assert!(matches!(
        c.confidence,
        Confidence::High | Confidence::Medium
    ));
    assert!(c
        .limitations
        .iter()
        .any(|l| l.contains("does not prove the drive will boot")));
}
