//! Evidence-based media classification. This layer only *describes* an inspected image with the
//! contract categories, a confidence level and the evidence behind them. It never changes which
//! creation method is chosen (that stays with [`crate::profile::recommend`]) and it never claims
//! a drive will boot: boot testing is a separate, physical stage.

use crate::inspect::{Arch, Container, HybridKind, ImageReport, OsFamily, WimMeta};
use crate::profile::{CreationMethod, Recommendation};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaClass {
    /// ISO/disk image whose own hybrid MBR/GPT was checked and is consistent, so a raw copy keeps its boot layout.
    VerifiedHybrid,
    WindowsInstaller,
    WinPeCompatible,
    RescueMedia,
    /// Bootable ISO without a usable hybrid partition table (needs extraction or a boot-loader chain).
    NonHybridBootable,
    /// Readable, but no category fits.
    Unknown,
    /// Recognised as a disk or ISO container, but this build has no valid way to use it.
    Unsupported,
}

impl MediaClass {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::VerifiedHybrid => "VERIFIED_HYBRID",
            Self::WindowsInstaller => "WINDOWS_INSTALLER",
            Self::WinPeCompatible => "WINPE_COMPATIBLE",
            Self::RescueMedia => "RESCUE_MEDIA",
            Self::NonHybridBootable => "NON_HYBRID_BOOTABLE",
            Self::Unknown => "UNKNOWN",
            Self::Unsupported => "UNSUPPORTED",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Confidence {
    High,
    Medium,
    Low,
}

impl Confidence {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::High => "HIGH",
            Self::Medium => "MEDIUM",
            Self::Low => "LOW",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Classification {
    pub class: MediaClass,
    pub confidence: Confidence,
    /// Product family when a name hint exists (for example "Linux Mint"). Always a hint: labels can be edited.
    pub family: Option<String>,
    /// Facts the decision rests on, each one found in the image.
    pub evidence: Vec<String>,
    /// What this classification does not establish, and what BootForge cannot do with the image.
    pub limitations: Vec<String>,
}

fn has(r: &ImageReport, p: &str) -> bool {
    r.probes.iter().any(|x| x == p)
}

fn label(r: &ImageReport) -> String {
    r.iso
        .as_ref()
        .map(|i| i.volume_id.clone())
        .or_else(|| r.tree.as_ref().map(|t| t.label.clone()))
        .unwrap_or_default()
}

/// Product-name hints from the volume label (ISO labels are editable, so this is never proof).
fn linux_family(label: &str) -> Option<&'static str> {
    let l = label.to_lowercase();
    const TABLE: &[(&str, &str)] = &[
        ("linux mint", "Linux Mint"),
        ("kali", "Kali Linux"),
        ("tails", "Tails"),
        ("ubuntu", "Ubuntu"),
        ("debian", "Debian"),
        ("fedora", "Fedora"),
        ("opensuse", "openSUSE"),
        ("arch_", "Arch Linux"),
        ("archlinux", "Arch Linux"),
    ];
    TABLE.iter().find(|(k, _)| l.contains(k)).map(|(_, v)| *v)
}

fn rescue_family(label: &str, r: &ImageReport) -> Option<&'static str> {
    let l = label.to_lowercase();
    const TABLE: &[(&str, &str)] = &[
        ("sysrescue", "SystemRescue"),
        ("systemrescue", "SystemRescue"),
        ("gparted", "GParted Live"),
        ("clonezilla", "Clonezilla"),
        ("rescatux", "Rescatux"),
        ("hiren", "Hiren's BootCD"),
        ("strelec", "Sergei Strelec"),
        ("sstr", "Sergei Strelec"),
    ];
    if let Some((_, v)) = TABLE.iter().find(|(k, _)| l.contains(k)) {
        return Some(v);
    }
    // A boot-set folder named after the project is also only a hint.
    r.windows_boot_sets
        .iter()
        .any(|s| s.dir.eq_ignore_ascii_case("sstr"))
        .then_some("Sergei Strelec")
}

fn wim_evidence(w: &WimMeta, ev: &mut Vec<String>, lim: &mut Vec<String>) {
    if !w.valid {
        lim.push(format!("{} does not have a valid WIM header", w.path));
        return;
    }
    let parts = if w.total_parts > 1 {
        format!(", part {} of {}", w.part_number, w.total_parts)
    } else {
        String::new()
    };
    let boot = if w.boot_index > 0 {
        format!(", image {} is marked bootable", w.boot_index)
    } else {
        ", no image is marked bootable".to_string()
    };
    ev.push(format!(
        "{} is a WIM file: {} image(s), {} compression, {} bytes{}{}",
        w.path, w.image_count, w.compression, w.size, parts, boot
    ));
    if w.compression == "LZMS" {
        lim.push(format!(
            "{} uses LZMS (ESD-style) compression; Windows Setup accepts it, but it cannot be split without wimlib",
            w.path
        ));
    }
}

fn boot_evidence(r: &ImageReport, ev: &mut Vec<String>) {
    if let Some(i) = &r.iso {
        ev.push(format!(
            "El Torito boot catalog: BIOS entry {}, UEFI entry {}",
            if i.bios_boot { "present" } else { "absent" },
            if i.efi_boot { "present" } else { "absent" }
        ));
    }
    if !r.arch.is_empty() {
        let a: Vec<_> = r
            .arch
            .iter()
            .map(|a| match a {
                Arch::X64 => "x64",
                Arch::X86 => "x86",
                Arch::Arm64 => "arm64",
                Arch::Arm => "arm",
            })
            .collect();
        ev.push(format!("UEFI loader(s) under efi/boot: {}", a.join(", ")));
    }
    match r.hybrid {
        HybridKind::None => {}
        h => ev.push(format!("partition table inside the image: {h:?}")),
    }
}

/// Every boot environment the structure shows. One image can carry several (for example a Windows PE boot
/// set next to a GRUB menu), so this is a list, not a single class. Each entry is a structural finding.
pub fn environments(r: &ImageReport) -> Vec<&'static str> {
    let mut e = Vec::new();
    if r.windows_boot_sets.iter().any(|s| !s.wims.is_empty()) {
        e.push("WINDOWS_PE_BOOT_SET");
    }
    if r.windows
        .as_ref()
        .is_some_and(|w| w.install_image.is_some())
        || has(r, "sources/install.swm")
    {
        e.push("WINDOWS_SETUP");
    }
    if has(r, "boot/grub/grub.cfg") {
        e.push("GRUB_MENU");
    }
    if has(r, "isolinux")
        || has(r, "isolinux/isolinux.bin")
        || has(r, "syslinux")
        || has(r, "boot/syslinux")
    {
        e.push("SYSLINUX_MENU");
    }
    if r.os == OsFamily::Linux {
        e.push("LINUX_DISTRIBUTION_LAYOUT");
    }
    e
}

/// Classify an inspected image. The recommendation is used only to state what this build can do.
pub fn classify(r: &ImageReport, rec: &Recommendation) -> Classification {
    let mut ev: Vec<String> = Vec::new();
    let mut lim: Vec<String> = Vec::new();
    let lbl = label(r);
    if !lbl.is_empty() {
        ev.push(format!("volume label: {lbl}"));
    }
    let done = |class, confidence, family: Option<String>, ev, lim| Classification {
        class,
        confidence,
        family,
        evidence: ev,
        limitations: lim,
    };

    if r.size_bytes == 0 || r.container == Container::Unknown {
        ev.push("no ISO 9660, UDF or consistent partition table structure was found".into());
        return done(MediaClass::Unknown, Confidence::High, None, ev, lim);
    }
    boot_evidence(r, &mut ev);
    for w in &r.wim {
        wim_evidence(w, &mut ev, &mut lim);
    }
    lim.push(
        "classification is from file structure only; it does not prove the drive will boot".into(),
    );
    lim.push("Secure Boot is not evaluated".into());

    // ---- Windows family -------------------------------------------------------------------
    let windows_like = r.os == OsFamily::Windows
        || (has(r, "boot/bcd") && (has(r, "sources/boot.wim") || has(r, "boot/boot.wim")));
    if windows_like {
        for p in [
            "bootmgr",
            "bootmgr.efi",
            "boot/bcd",
            "efi/microsoft/boot/bcd",
            "boot/boot.sdi",
            "sources/boot.wim",
            "boot/boot.wim",
            "sources/install.wim",
            "sources/install.esd",
            "sources/install.swm",
            "sources/setup.exe",
        ] {
            if has(r, p) {
                ev.push(format!("found {p}"));
            }
        }
        lim.push("the BCD boot configuration is detected but not parsed".into());
        let installer = r
            .windows
            .as_ref()
            .is_some_and(|w| w.install_image.is_some())
            || has(r, "sources/install.swm");
        let rescue = rescue_family(&lbl, r);
        if installer {
            let server = {
                let l = lbl.to_lowercase();
                l.contains("server") || l.starts_with("sss_")
            };
            let setup = has(r, "sources/setup.exe") || has(r, "setup.exe");
            let boot =
                has(r, "bootmgr") || has(r, "bootmgr.efi") || has(r, "efi/microsoft/boot/bcd");
            let conf = if setup && boot && has(r, "sources/boot.wim") {
                Confidence::High
            } else {
                Confidence::Medium
            };
            let fam = if server {
                lim.push("the label suggests Windows Server; server and client media are prepared the same way and Server media has not been tested".into());
                Some("Windows Server (label hint)".to_string())
            } else {
                Some("Windows installation media".to_string())
            };
            if r.windows.as_ref().is_some_and(|w| w.install_exceeds_fat32) {
                lim.push("the install image is 4 GiB or larger: FAT32 cannot hold it and splitting needs wimlib, so this build refuses it".into());
            }
            if r.windows.as_ref().is_some_and(|w| w.install_size_uncertain) {
                lim.push("the install image size could not be established".into());
            }
            return done(MediaClass::WindowsInstaller, conf, fam, ev, lim);
        }
        // boot.wim only: a PE / recovery environment
        if let Some(name) = rescue {
            lim.push(format!(
                "recognised only by name ({name}); its real boot layout has not been tested here and may differ between versions"
            ));
            return done(
                MediaClass::RescueMedia,
                Confidence::Low,
                Some(name.to_string()),
                ev,
                lim,
            );
        }
        let boot_wim = has(r, "sources/boot.wim") || has(r, "boot/boot.wim");
        let conf = if boot_wim
            && (has(r, "boot/bcd") || has(r, "efi/microsoft/boot/bcd"))
            && !r.arch.is_empty()
        {
            Confidence::Medium
        } else {
            Confidence::Low
        };
        lim.push("Windows PE layouts differ between vendors; only the generic boot.wim structure was checked".into());
        return done(
            MediaClass::WinPeCompatible,
            conf,
            Some("Windows PE / recovery".into()),
            ev,
            lim,
        );
    }

    // ---- Windows boot set outside sources/ (Windows PE rescue discs) -------------------------
    // bootmgr + BCD/boot.sdi + a WIM in one folder is how WinPE rescue media is laid out. A GRUB menu next
    // to it makes the disc a multi-boot rescue disc, not a Linux distribution and not Windows Setup media.
    let pe_sets: Vec<_> = r
        .windows_boot_sets
        .iter()
        .filter(|s| !s.wims.is_empty())
        .collect();
    if !pe_sets.is_empty() {
        for s in &pe_sets {
            let mut parts = vec!["bootmgr"];
            if s.bcd {
                parts.push("BCD");
            }
            if s.boot_sdi {
                parts.push("boot.sdi");
            }
            let dir = if s.dir.is_empty() {
                "(image root)".to_string()
            } else {
                format!("{}/", s.dir)
            };
            ev.push(format!(
                "Windows boot files in {dir}: {} and {} WIM file(s)",
                parts.join(", "),
                s.wims.len()
            ));
        }
        if has(r, "efi/microsoft/boot/bcd") {
            ev.push("found efi/microsoft/boot/bcd".into());
        }
        let grub = has(r, "boot/grub/grub.cfg");
        if grub {
            ev.push(format!(
                "GRUB menu: boot/grub/grub.cfg and {} other .cfg file(s)",
                r.grub_cfg_count.saturating_sub(1)
            ));
        }
        let bootable_wim = r.wim.iter().any(|w| {
            w.valid && w.boot_index > 0 && pe_sets.iter().any(|s| s.wims.contains(&w.path))
        });
        let unreadable = r.wim.iter().any(|w| !w.valid);
        lim.push("the BCD, the GRUB configuration and the inside of the WIM files are not parsed; a WIM that is marked bootable is consistent with Windows PE but does not prove it".into());
        if grub {
            lim.push("a Windows boot manager and a GRUB menu coexist; which one a computer reaches in BIOS or UEFI mode depends on the firmware and on the image's own switching files, and was not tested".into());
        }
        if unreadable || r.wim.is_empty() {
            lim.push("a WIM header could not be read, so whether the WIM files are bootable is not established".into());
        }
        let family = rescue_family(&lbl, r);
        if let Some(f) = family {
            lim.push(format!("the family \"{f}\" comes from the volume or folder name; names can be changed, so treat it as a hint"));
        }
        if rec.method == Some(CreationMethod::RawWrite) && rec.executable {
            lim.push("will be copied block for block; persistence is not supported".into());
        } else {
            lim.push("this build cannot prepare it: raw writing would not boot without a hybrid partition table, and this layout is not one BootForge can extract safely".into());
        }
        let boot_entries = r.iso.as_ref().is_some_and(|i| i.bios_boot || i.efi_boot);
        let conf = if bootable_wim && boot_entries {
            Confidence::Medium
        } else {
            Confidence::Low
        };
        let (class, fam) = if grub || family.is_some() {
            (MediaClass::RescueMedia, family.map(str::to_string))
        } else {
            (
                MediaClass::WinPeCompatible,
                Some("Windows PE / recovery".to_string()),
            )
        };
        return done(class, conf, fam, ev, lim);
    }

    // ---- Everything else --------------------------------------------------------------------
    for p in [
        "isolinux",
        "isolinux/isolinux.bin",
        "boot/grub",
        "boot/grub/grub.cfg",
        "boot/grub/efi.img",
        "efi/boot/grubx64.efi",
        "casper",
        "live",
        "liveos",
        ".disk/info",
    ] {
        if has(r, p) {
            ev.push(format!("found {p}"));
        }
    }
    if r.os == OsFamily::Linux {
        ev.push(format!("Linux markers: {}", r.linux_markers.join(", ")));
    } else if !r.linux_markers.is_empty() {
        ev.push(format!(
            "boot-loader files: {} (these do not identify an operating system)",
            r.linux_markers.join(", ")
        ));
    }
    let family = rescue_family(&lbl, r).or_else(|| linux_family(&lbl));
    if let Some(f) = family {
        lim.push(format!("the family \"{f}\" comes from the volume label; labels can be changed, so treat it as a hint"));
    }
    let rescue = rescue_family(&lbl, r);
    let has_boot_path =
        r.iso.as_ref().is_some_and(|i| i.bios_boot || i.efi_boot) || !r.arch.is_empty();

    if r.raw_write_viable {
        ev.push("the image's own partition table is consistent and lies inside the image".into());
        let conf = if has_boot_path || r.hybrid != HybridKind::None && r.os == OsFamily::Linux {
            Confidence::High
        } else {
            Confidence::Medium
        };
        if r.os != OsFamily::Linux {
            lim.push("nothing identifies the operating system inside; only the partition table was verified".into());
        }
        if rec.method == Some(CreationMethod::RawWrite) && rec.executable {
            lim.push("will be copied block for block; persistence is not supported".into());
        }
        let class = if rescue.is_some() {
            MediaClass::RescueMedia
        } else {
            MediaClass::VerifiedHybrid
        };
        return done(class, conf, family.map(str::to_string), ev, lim);
    }

    if r.container == Container::Iso9660 && has_boot_path {
        ev.push("the ISO has boot entries but no usable hybrid partition table".into());
        if rec.executable {
            lim.push("can only be prepared by extraction (UEFI only), which is allowed for a short list of layouts".into());
        } else {
            lim.push("this build cannot prepare it: raw writing would not boot, and its layout is not one BootForge can extract safely".into());
        }
        let conf = if r.os == OsFamily::Linux {
            Confidence::Medium
        } else {
            Confidence::Low
        };
        return done(
            MediaClass::NonHybridBootable,
            conf,
            family.map(str::to_string),
            ev,
            lim,
        );
    }

    if rec.profile.is_none() && r.container != Container::Unknown {
        // Recognised container, but nothing usable: truncated ISO, inconsistent table, unreadable UDF.
        for w in &r.warnings {
            ev.push(format!("warning: {w}"));
        }
        lim.push("this build has no valid preparation method for the image".into());
        return done(MediaClass::Unsupported, Confidence::Medium, None, ev, lim);
    }
    done(
        MediaClass::Unknown,
        Confidence::Low,
        family.map(str::to_string),
        ev,
        lim,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inspect::testimg::*;
    use crate::{inspect_image, recommend};
    use std::io::Cursor;

    /// build_iso points every file at sector 1000; give the image data there so the file tree opens.
    fn pad(mut img: Vec<u8>) -> Vec<u8> {
        let need = 1000 * 2048 + 8192;
        if img.len() < need {
            img.resize(need, 0);
        }
        img
    }
    fn cls(img: Vec<u8>) -> (ImageReport, Classification) {
        let r = inspect_image(&mut Cursor::new(img)).unwrap();
        let c = classify(&r, &recommend(&r));
        (r, c)
    }
    fn with_label(img: Vec<u8>, label: &str) -> Classification {
        let mut r = inspect_image(&mut Cursor::new(img)).unwrap();
        r.iso.as_mut().unwrap().volume_id = label.to_string();
        classify(&r, &recommend(&r))
    }
    fn text(c: &Classification) -> String {
        format!("{} | {}", c.evidence.join(" | "), c.limitations.join(" | "))
    }

    fn windows_tree(extra: Vec<Node>, install: u32) -> Vec<Node> {
        let mut root = vec![
            file("bootmgr", 1),
            dir("boot", vec![file("bcd", 1)]),
            dir("efi", vec![dir("boot", vec![file("bootx64.efi", 1)])]),
            dir(
                "sources",
                vec![
                    file("boot.wim", 10),
                    file("install.wim", install),
                    file("setup.exe", 1),
                ],
            ),
        ];
        root.extend(extra);
        root
    }

    #[test]
    fn hybrid_linux_is_verified_hybrid_with_high_confidence_and_evidence() {
        let (_, c) = cls(build_iso(
            vec![dir("casper", vec![])],
            Some((true, true)),
            true,
            false,
        ));
        assert_eq!(c.class, MediaClass::VerifiedHybrid);
        assert_eq!(c.confidence, Confidence::High);
        let t = text(&c);
        assert!(
            t.contains("El Torito boot catalog: BIOS entry present, UEFI entry present"),
            "{t}"
        );
        assert!(t.contains("partition table inside the image"), "{t}");
        assert!(t.contains("found casper"), "{t}");
        assert!(t.contains("does not prove the drive will boot"), "{t}");
        assert!(t.contains("Secure Boot is not evaluated"), "{t}");
    }

    #[test]
    fn distribution_names_are_hints_taken_from_the_label_only() {
        let img = || {
            build_iso(
                vec![dir("casper", vec![])],
                Some((true, false)),
                true,
                false,
            )
        };
        for (label, family) in [
            ("Linux Mint 22.3 Cinnamon 64-bit", "Linux Mint"),
            ("Kali Live", "Kali Linux"),
            ("TAILS 6.9", "Tails"),
            ("Ubuntu 24.04 LTS amd64", "Ubuntu"),
            ("Debian 12.5.0 amd64 n", "Debian"),
            ("Fedora-WS-Live-40", "Fedora"),
        ] {
            let c = with_label(img(), label);
            assert_eq!(c.class, MediaClass::VerifiedHybrid, "{label}");
            assert_eq!(c.family.as_deref(), Some(family), "{label}");
            assert!(text(&c).contains("labels can be changed"), "{label}");
        }
        // no name hint -> no family claim
        let c = with_label(img(), "CDROM");
        assert_eq!(c.family, None);
    }

    #[test]
    fn linux_rescue_media_is_recognised_by_label_but_still_hybrid_checked() {
        let c = with_label(
            build_iso(vec![dir("live", vec![])], Some((true, false)), true, false),
            "SYSRESCUE1109",
        );
        assert_eq!(c.class, MediaClass::RescueMedia);
        assert_eq!(c.family.as_deref(), Some("SystemRescue"));
    }

    #[test]
    fn windows_installer_is_identified_from_structure_with_high_confidence() {
        let (_, c) = cls(pad(build_iso(
            windows_tree(vec![], 10),
            Some((true, true)),
            false,
            false,
        )));
        assert_eq!(c.class, MediaClass::WindowsInstaller);
        assert_eq!(c.confidence, Confidence::High);
        let t = text(&c);
        for needle in [
            "found bootmgr",
            "found boot/bcd",
            "found sources/install.wim",
            "found sources/setup.exe",
            "BCD boot configuration is detected but not parsed",
        ] {
            assert!(t.contains(needle), "{needle}: {t}");
        }
    }

    #[test]
    fn windows_server_is_only_a_label_hint_and_is_not_claimed_as_tested() {
        let c = with_label(
            build_iso(windows_tree(vec![], 10), Some((true, true)), false, false),
            "SSS_X64FRE_EN-US_DV9",
        );
        assert_eq!(c.class, MediaClass::WindowsInstaller);
        assert_eq!(c.family.as_deref(), Some("Windows Server (label hint)"));
        assert!(text(&c).contains("Server media has not been tested"));
        let c = with_label(
            build_iso(windows_tree(vec![], 10), Some((true, true)), false, false),
            "CCCOMA_X64FRE_EN-US_DV9",
        );
        assert_eq!(c.family.as_deref(), Some("Windows installation media"));
    }

    #[test]
    fn windows_install_image_of_4_gib_or_more_stays_a_windows_installer_with_the_limit_stated() {
        let (r, c) = cls(build_iso(
            windows_tree(vec![], 0xFFFF_FFFF),
            Some((true, true)),
            false,
            false,
        ));
        assert_eq!(c.class, MediaClass::WindowsInstaller);
        assert!(text(&c).contains("4 GiB or larger"), "{}", text(&c));
        assert!(!recommend(&r).executable, "this build must still refuse it");
    }

    #[test]
    fn winpe_without_an_install_image_is_winpe_compatible() {
        let (_, c) = cls(pad(build_iso(
            vec![
                file("bootmgr", 1),
                dir("boot", vec![file("bcd", 1)]),
                dir("efi", vec![dir("boot", vec![file("bootx64.efi", 1)])]),
                dir("sources", vec![file("boot.wim", 10)]),
            ],
            Some((true, true)),
            false,
            false,
        )));
        assert_eq!(c.class, MediaClass::WinPeCompatible);
        assert_eq!(c.confidence, Confidence::Medium);
        assert!(text(&c).contains("Windows PE layouts differ between vendors"));
    }

    #[test]
    fn strelec_style_name_gives_rescue_media_with_low_confidence_and_an_honest_limit() {
        let c = with_label(
            build_iso(
                vec![
                    file("bootmgr", 1),
                    dir("boot", vec![file("bcd", 1)]),
                    dir("sources", vec![file("boot.wim", 10)]),
                ],
                Some((true, false)),
                false,
                false,
            ),
            "SSTR",
        );
        assert_eq!(c.class, MediaClass::RescueMedia);
        assert_eq!(c.confidence, Confidence::Low);
        assert_eq!(c.family.as_deref(), Some("Sergei Strelec"));
        assert!(text(&c).contains("recognised only by name"));
    }

    #[test]
    fn non_hybrid_linux_is_non_hybrid_bootable() {
        let (_, c) = cls(build_iso(
            vec![dir("isolinux", vec![])],
            Some((true, false)),
            false,
            false,
        ));
        assert_eq!(c.class, MediaClass::NonHybridBootable);
        assert!(text(&c).contains("no usable hybrid partition table"));
        assert!(text(&c).contains("this build cannot prepare it"));
    }

    #[test]
    fn unrecognised_and_unusable_images_are_never_called_compatible() {
        let (_, c) = cls(vec![7u8; 4096]);
        assert_eq!(c.class, MediaClass::Unknown);
        let (_, c) = cls(vec![0u8; 4096]);
        assert_eq!(c.class, MediaClass::Unknown);
        // a readable ISO with nothing bootable in it
        let (_, c) = cls(build_iso(vec![file("readme", 1)], None, false, false));
        assert_eq!(c.class, MediaClass::Unsupported);
        assert!(text(&c).contains("no valid preparation method"));
    }

    #[test]
    fn class_and_confidence_strings_are_the_contract_values() {
        let all = [
            MediaClass::VerifiedHybrid,
            MediaClass::WindowsInstaller,
            MediaClass::WinPeCompatible,
            MediaClass::RescueMedia,
            MediaClass::NonHybridBootable,
            MediaClass::Unknown,
            MediaClass::Unsupported,
        ];
        let s: Vec<_> = all.iter().map(|c| c.as_str()).collect();
        assert_eq!(
            s,
            [
                "VERIFIED_HYBRID",
                "WINDOWS_INSTALLER",
                "WINPE_COMPATIBLE",
                "RESCUE_MEDIA",
                "NON_HYBRID_BOOTABLE",
                "UNKNOWN",
                "UNSUPPORTED"
            ]
        );
        assert_eq!(
            [Confidence::High, Confidence::Medium, Confidence::Low].map(Confidence::as_str),
            ["HIGH", "MEDIUM", "LOW"]
        );
    }

    #[test]
    fn classification_does_not_change_what_the_engine_will_do() {
        // The same images, before and after: profile/method/executable come only from recommend().
        for img in [
            build_iso(
                vec![dir("casper", vec![])],
                Some((true, false)),
                true,
                false,
            ),
            build_iso(windows_tree(vec![], 10), Some((true, true)), false, false),
            build_iso(
                vec![dir("isolinux", vec![])],
                Some((true, false)),
                false,
                false,
            ),
        ] {
            let r = inspect_image(&mut Cursor::new(img)).unwrap();
            let before = recommend(&r);
            let _ = classify(&r, &before);
            assert_eq!(before, recommend(&r));
        }
    }

    #[test]
    fn wim_header_facts_are_read_from_the_first_208_bytes_only() {
        // install.wim in build_iso always starts at sector 1000
        let mut img = pad(build_iso(
            windows_tree(vec![], 4096),
            Some((true, true)),
            false,
            false,
        ));
        let at = 1000 * 2048;
        if img.len() < at + 4096 {
            img.resize(at + 4096, 0);
        }
        let h = &mut img[at..at + 208];
        h[0..8].copy_from_slice(b"MSWIM\0\0\0");
        h[8..12].copy_from_slice(&208u32.to_le_bytes());
        h[12..16].copy_from_slice(&0x10d00u32.to_le_bytes());
        h[16..20].copy_from_slice(&(0x2u32 | 0x4_0000).to_le_bytes()); // compressed, LZX
        h[40..42].copy_from_slice(&1u16.to_le_bytes());
        h[42..44].copy_from_slice(&1u16.to_le_bytes());
        h[44..48].copy_from_slice(&4u32.to_le_bytes());
        let (r, c) = cls(img);
        let w = r
            .wim
            .iter()
            .find(|w| w.path.to_lowercase().ends_with("install.wim"))
            .expect("wim meta");
        assert!(w.valid);
        assert_eq!((w.image_count, w.compression, w.total_parts), (4, "LZX", 1));
        assert!(
            text(&c).contains("4 image(s), LZX compression"),
            "{}",
            text(&c)
        );
    }

    #[test]
    fn a_file_that_is_not_a_wim_is_reported_as_invalid_not_trusted() {
        let (r, c) = cls(pad(build_iso(
            windows_tree(vec![], 4096),
            Some((true, true)),
            false,
            false,
        )));
        assert!(r.wim.iter().all(|w| !w.valid));
        assert!(text(&c).contains("does not have a valid WIM header"));
    }

    // ---- Multi-boot rescue media (Windows PE boot set + GRUB menu) -------------------------------
    // Synthetic layout built from file *names* in a public 7-Zip listing of a rescue disc. No file
    // content from any real image is included.
    fn put_wim_header(img: &mut Vec<u8>, boot_index: u32) {
        let at = 1000 * 2048;
        if img.len() < at + 4096 {
            img.resize(at + 4096, 0);
        }
        let h = &mut img[at..at + 208];
        h[0..8].copy_from_slice(b"MSWIM\0\0\0");
        h[8..12].copy_from_slice(&208u32.to_le_bytes());
        h[12..16].copy_from_slice(&0x10d00u32.to_le_bytes());
        h[16..20].copy_from_slice(&(0x2u32 | 0x8_0000).to_le_bytes()); // compressed, LZMS
        h[40..42].copy_from_slice(&1u16.to_le_bytes());
        h[42..44].copy_from_slice(&1u16.to_le_bytes());
        h[44..48].copy_from_slice(&2u32.to_le_bytes());
        h[120..124].copy_from_slice(&boot_index.to_le_bytes());
    }

    fn rescue_tree(with_grub: bool) -> Vec<Node> {
        rescue_tree_named(with_grub, "sstr")
    }

    fn rescue_tree_named(with_grub: bool, set_dir: &'static str) -> Vec<Node> {
        let mut root = vec![
            file("bootmgr", 1),
            dir(
                "efi",
                vec![
                    dir(
                        "boot",
                        vec![file("bootx64.efi", 1), file("bootaa64.efi", 1)],
                    ),
                    dir("microsoft", vec![dir("boot", vec![file("bcd", 1)])]),
                ],
            ),
            dir(
                set_dir,
                vec![
                    file("bootmgr", 1),
                    file("bcd", 1),
                    file("boot.sdi", 1),
                    file("strelec10x64eng.wim", 4096),
                    file("strelec11x64eng.wim", 4096),
                    // placeholder text files, not installers
                    dir("_win", vec![dir("1064", vec![file("install.wim.txt", 16)])]),
                ],
            ),
            dir("linux", vec![dir("clonezilla64", vec![])]),
        ];
        if with_grub {
            root.push(dir(
                "boot",
                vec![dir(
                    "grub",
                    vec![
                        file("grub.cfg", 1),
                        file("kali.cfg", 1),
                        file("clonezilla64.cfg", 1),
                    ],
                )],
            ));
        }
        root
    }

    #[test]
    fn windows_pe_plus_grub_disc_is_rescue_media_not_linux() {
        let mut img = pad(build_iso(
            rescue_tree(true),
            Some((true, true)),
            false,
            false,
        ));
        put_wim_header(&mut img, 1);
        let mut r = inspect_image(&mut Cursor::new(img)).unwrap();
        r.iso.as_mut().unwrap().volume_id = "USB_STRELEC".into();
        let rec = recommend(&r);
        let c = classify(&r, &rec);
        // GRUB is a boot loader, not an operating system
        assert_ne!(r.os, OsFamily::Linux);
        assert!(r.linux_markers.contains(&"boot/grub".to_string()));
        assert_eq!(c.class, MediaClass::RescueMedia, "{}", text(&c));
        assert_eq!(c.confidence, Confidence::Medium);
        assert_eq!(c.family.as_deref(), Some("Sergei Strelec"));
        let t = text(&c).to_lowercase();
        assert!(t.contains("windows boot files in sstr/"), "{t}");
        assert!(
            t.contains("bootmgr, bcd, boot.sdi and 2 wim file(s)"),
            "{t}"
        );
        assert!(
            t.contains("grub menu: boot/grub/grub.cfg and 2 other"),
            "{t}"
        );
        assert!(t.contains("image 1 is marked bootable"), "{t}");
        assert!(!t.contains("linux markers"), "{t}");
        assert!(t.contains("not parsed"), "{t}");
        assert!(t.contains("does not prove the drive will boot"), "{t}");
        // raw-write safety is untouched: no hybrid table => nothing is writable
        assert!(!rec.executable);
        assert_eq!(rec.method, None);
        assert!(!r.raw_write_viable);
    }

    #[test]
    fn placeholder_install_wim_txt_files_do_not_make_it_a_windows_installer() {
        let (r, c) = cls(pad(build_iso(
            rescue_tree(true),
            Some((true, true)),
            false,
            false,
        )));
        assert_eq!(r.os, OsFamily::Unknown);
        assert!(r.windows.is_none());
        assert_ne!(c.class, MediaClass::WindowsInstaller);
    }

    #[test]
    fn unreadable_or_unmarked_wims_lower_confidence_and_say_so() {
        // no WIM header written: files are zeros
        let (_, c) = cls(pad(build_iso(
            rescue_tree(true),
            Some((true, true)),
            false,
            false,
        )));
        assert_eq!(c.class, MediaClass::RescueMedia);
        assert_eq!(c.confidence, Confidence::Low);
        assert!(text(&c).contains("could not be read"), "{}", text(&c));
        // valid headers but none marked bootable
        let mut img = pad(build_iso(
            rescue_tree(true),
            Some((true, true)),
            false,
            false,
        ));
        put_wim_header(&mut img, 0);
        let (_, c) = cls(img);
        assert_eq!(c.confidence, Confidence::Low);
        assert!(text(&c).contains("no image is marked bootable"));
    }

    #[test]
    fn windows_pe_boot_set_without_grub_or_name_is_winpe_compatible() {
        let mut img = pad(build_iso(
            rescue_tree_named(false, "pe"),
            Some((true, true)),
            false,
            false,
        ));
        put_wim_header(&mut img, 2);
        let (_, c) = cls(img);
        assert_eq!(c.class, MediaClass::WinPeCompatible, "{}", text(&c));
        assert_eq!(c.confidence, Confidence::Medium);
        assert!(!text(&c).to_lowercase().contains("grub menu"));
    }

    #[test]
    fn boot_loader_files_alone_never_decide_the_operating_system() {
        for (name, kids) in [
            (
                "grub-only",
                vec![dir("boot", vec![dir("grub", vec![file("grub.cfg", 1)])])],
            ),
            (
                "isolinux-only",
                vec![dir("isolinux", vec![file("isolinux.bin", 1)])],
            ),
        ] {
            let (r, c) = cls(pad(build_iso(kids, Some((true, true)), false, false)));
            assert_eq!(r.os, OsFamily::Unknown, "{name}");
            let t = text(&c);
            assert!(
                t.contains("do not identify an operating system"),
                "{name}: {t}"
            );
            assert!(!t.contains("Linux markers"), "{name}: {t}");
        }
    }

    #[test]
    fn linux_distribution_layouts_are_still_linux() {
        let (r, c) = cls(pad(build_iso(
            vec![
                dir("casper", vec![]),
                dir(".disk", vec![file("info", 1)]),
                dir("boot", vec![dir("grub", vec![file("grub.cfg", 1)])]),
            ],
            Some((true, true)),
            false,
            false,
        )));
        assert_eq!(r.os, OsFamily::Linux);
        assert!(text(&c).contains("Linux markers: casper"), "{}", text(&c));
    }

    #[test]
    fn a_windows_installer_that_also_has_grub_stays_a_windows_installer() {
        let (r, c) = cls(pad(build_iso(
            windows_tree(
                vec![dir("boot", vec![dir("grub", vec![file("grub.cfg", 1)])])],
                4096,
            ),
            Some((true, true)),
            false,
            false,
        )));
        assert_eq!(r.os, OsFamily::Windows);
        assert_eq!(c.class, MediaClass::WindowsInstaller);
    }

    #[test]
    fn rescue_classification_does_not_change_what_may_be_written() {
        for grub in [true, false] {
            let r = inspect_image(&mut Cursor::new(pad(build_iso(
                rescue_tree(grub),
                Some((true, true)),
                false,
                false,
            ))))
            .unwrap();
            let before = recommend(&r);
            let _ = classify(&r, &before);
            assert_eq!(before, recommend(&r));
            assert!(!before.executable);
            assert!(before
                .reasons
                .iter()
                .any(|x| x.contains("raw writing would not produce bootable media")));
        }
    }

    #[test]
    fn one_image_can_report_several_boot_environments() {
        let (r, _) = cls(pad(build_iso(
            rescue_tree(true),
            Some((true, true)),
            false,
            false,
        )));
        let e = environments(&r);
        assert!(
            e.contains(&"WINDOWS_PE_BOOT_SET") && e.contains(&"GRUB_MENU"),
            "{e:?}"
        );
        assert!(!e.contains(&"LINUX_DISTRIBUTION_LAYOUT") && !e.contains(&"WINDOWS_SETUP"));
        let (r, _) = cls(pad(build_iso(
            vec![dir("casper", vec![]), dir("isolinux", vec![])],
            Some((true, true)),
            true,
            false,
        )));
        let e = environments(&r);
        assert!(
            e.contains(&"LINUX_DISTRIBUTION_LAYOUT") && e.contains(&"SYSLINUX_MENU"),
            "{e:?}"
        );
    }
}
