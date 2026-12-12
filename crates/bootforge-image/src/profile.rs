//! Centralised media profile registry. A profile is chosen from the *inspected*
//! image structure and decides which creation methods are legitimate.

use crate::inspect::{Arch, Container, HybridKind, ImageReport, OsFamily};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ProfileId {
    LinuxHybridIso,
    LinuxIso,
    LinuxImg,
    WindowsInstallIso,
    WindowsDiskImg,
    WindowsRecovery,
    GenericHybrid,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CreationMethod {
    RawWrite,
    /// Extraction onto a freshly formatted FAT32/NTFS volume.
    IsoExtract,
}

#[derive(Debug, Clone, Copy)]
pub struct MediaProfile {
    pub id: ProfileId,
    pub name: &'static str,
    pub methods: &'static [CreationMethod],
    pub architectures: &'static [Arch],
    pub partition_schemes: &'static str,
    pub filesystems: &'static str,
    pub boot_requirements: &'static str,
    pub validation: &'static str,
    pub target_requirements: &'static str,
    pub verification: &'static str,
    /// Whether this build implements every method (extraction is not implemented).
    pub extraction_implemented: bool,
    /// What an image must look like for this profile to be chosen.
    pub characteristics: &'static str,
    /// What the prepared media provides for legacy BIOS firmware. Never a boot-test result.
    pub bios_boot: &'static str,
    /// What the prepared media provides for UEFI firmware. Never a boot-test result.
    pub uefi_boot: &'static str,
    /// BootForge does not evaluate Secure Boot; this says what depends on what.
    pub secure_boot: &'static str,
    /// Tools or libraries beyond BootForge itself that the method needs.
    pub external_tools: &'static str,
    pub known_limitations: &'static str,
}

use CreationMethod::*;
const ALL_ARCH: &[Arch] = &[Arch::X64, Arch::X86, Arch::Arm64, Arch::Arm];

pub const PROFILES: &[MediaProfile] = &[
    MediaProfile {
        id: ProfileId::LinuxHybridIso,
        name: "Linux Hybrid ISO",
        methods: &[RawWrite],
        architectures: ALL_ARCH,
        partition_schemes: "Preserved from image (MBR and/or GPT)",
        filesystems: "Preserved from image (ISO9660 + embedded FAT ESP)",
        boot_requirements: "El Torito and/or hybrid MBR/GPT in image",
        validation: "Volume size <= file size; MBR/GPT partitions within image",
        target_requirements: "Capacity >= image size, 512/4096-byte logical blocks",
        verification: "Full read-back byte comparison + SHA-256",
        extraction_implemented: false,
        characteristics: "An ISO 9660 image with a consistent hybrid MBR and/or GPT and Linux boot markers",
        bios_boot: "Preserved from the image: works only if the image itself carries BIOS boot code (hybrid MBR / isolinux). BootForge does not add any",
        uefi_boot: "Preserved from the image: works only if the image carries an EFI System Partition or a GPT the firmware can read",
        secure_boot: "Not assessed. Depends on whether the image ships Microsoft-signed loaders (for example shim); BootForge does not modify them",
        external_tools: "None",
        known_limitations: "Persistence is not implemented. Whether the result boots is decided by the image and your computer",
    },
    MediaProfile {
        id: ProfileId::LinuxIso,
        name: "Linux ISO (non-hybrid)",
        methods: &[IsoExtract],
        architectures: ALL_ARCH,
        partition_schemes: "GPT with one EFI System Partition (UEFI only)",
        filesystems: "FAT32 (every file < 4 GiB)",
        boot_requirements: "EFI/BOOT/BOOT*.EFI in the image and a Debian-family live layout whose loader finds its files without a volume label; boot not validated by BootForge",
        validation: "UDF/Joliet tree readable; EFI loader present; Debian-family markers; no file >= 4 GiB",
        target_requirements: "Capacity >= extracted size + filesystem overhead",
        verification: "Re-read FAT32 structures and every file byte-for-byte",
        extraction_implemented: true,
        characteristics: "A non-hybrid Linux ISO with a Debian-family live/installer layout and an EFI loader",
        bios_boot: "Not provided: extracted media is UEFI only (no BIOS boot code is written)",
        uefi_boot: "Yes, if the image has the EFI loader for your architecture; not tested by BootForge",
        secure_boot: "Not assessed. The copied loaders keep whatever signatures they had; BootForge does not verify or alter them",
        external_tools: "None",
        known_limitations: "Allow-listed Debian-family layouts only; other distributions are refused. Needs a UDF/Joliet tree for long names",
    },
    MediaProfile {
        id: ProfileId::LinuxImg,
        name: "Linux IMG",
        methods: &[RawWrite],
        architectures: ALL_ARCH,
        partition_schemes: "Preserved from image",
        filesystems: "Preserved from image",
        boot_requirements: "Partition table inside image",
        validation: "Valid MBR/GPT contained in image",
        target_requirements: "Capacity >= image size",
        verification: "Full read-back byte comparison + SHA-256",
        extraction_implemented: false,
        characteristics: "A raw disk image with a consistent partition table and Linux markers",
        bios_boot: "Preserved from the image: works only if the image itself carries BIOS boot code (hybrid MBR / isolinux). BootForge does not add any",
        uefi_boot: "Preserved from the image: works only if the image carries an EFI System Partition or a GPT the firmware can read",
        secure_boot: "Not assessed. Depends on whether the image ships Microsoft-signed loaders (for example shim); BootForge does not modify them",
        external_tools: "None",
        known_limitations: "No inspection of the filesystems inside the image",
    },
    MediaProfile {
        id: ProfileId::WindowsInstallIso,
        name: "Windows Installation ISO",
        methods: &[IsoExtract],
        architectures: &[Arch::X64, Arch::X86, Arch::Arm64],
        partition_schemes: "GPT with one EFI System Partition (UEFI only; no legacy BIOS boot)",
        filesystems: "FAT32 (every file < 4 GiB). Split WIM and NTFS/UEFI:NTFS are not implemented",
        boot_requirements: "efi\\boot\\boot*.efi, sources\\boot.wim; boot not validated by BootForge",
        validation: "UDF/Joliet tree readable; install image sized from the UDF tree; no file >= 4 GiB",
        target_requirements: "Capacity >= extracted size + filesystem overhead",
        verification: "Re-read FAT32 structures and every file byte-for-byte",
        extraction_implemented: true,
        characteristics: "A Windows ISO with sources\\install.wim or install.esd, a boot manager and a UEFI loader",
        bios_boot: "Not provided: extracted media is UEFI only (no BIOS boot code is written)",
        uefi_boot: "Yes, if the image has the EFI loader for your architecture; not tested by BootForge",
        secure_boot: "Not assessed. The copied loaders keep whatever signatures they had; Windows media is normally Microsoft-signed",
        external_tools: "None today. A WIM of 4 GiB or more would need wimlib, which is not included",
        known_limitations: "UEFI only. Install images of 4 GiB or more are refused. No NTFS or UEFI:NTFS. Windows Server media is handled by the same method and has not been tested",
    },
    MediaProfile {
        id: ProfileId::WindowsDiskImg,
        name: "Windows Disk IMG",
        methods: &[RawWrite],
        architectures: &[Arch::X64, Arch::X86, Arch::Arm64],
        partition_schemes: "Preserved from image",
        filesystems: "Preserved from image",
        boot_requirements: "Partition table and boot files inside image",
        validation: "Valid MBR/GPT contained in image",
        target_requirements: "Capacity >= image size",
        verification: "Full read-back byte comparison + SHA-256",
        extraction_implemented: false,
        characteristics: "A raw Windows disk image with a consistent partition table",
        bios_boot: "Preserved from the image: works only if the image itself carries BIOS boot code (hybrid MBR / isolinux). BootForge does not add any",
        uefi_boot: "Preserved from the image: works only if the image carries an EFI System Partition or a GPT the firmware can read",
        secure_boot: "Not assessed. Depends on whether the image ships Microsoft-signed loaders (for example shim); BootForge does not modify them",
        external_tools: "None",
        known_limitations: "No inspection of the filesystems inside the image",
    },
    MediaProfile {
        id: ProfileId::WindowsRecovery,
        name: "Windows Recovery Media",
        methods: &[IsoExtract, RawWrite],
        architectures: &[Arch::X64, Arch::X86, Arch::Arm64],
        partition_schemes: "GPT with one EFI System Partition (UEFI only)",
        filesystems: "FAT32 (every file < 4 GiB)",
        boot_requirements: "boot.wim based WinRE/WinPE; boot not validated by BootForge",
        validation: "sources\\boot.wim present, no install image",
        target_requirements: "Capacity >= extracted size + filesystem overhead",
        verification: "Re-read FAT32 structures and every file byte-for-byte",
        extraction_implemented: true,
        characteristics: "A Windows PE / recovery ISO with sources\\boot.wim and no install image",
        bios_boot: "Not provided: extracted media is UEFI only (no BIOS boot code is written)",
        uefi_boot: "Yes, if the image has the EFI loader for your architecture; not tested by BootForge",
        secure_boot: "Not assessed. The copied loaders keep whatever signatures they had; Windows media is normally Microsoft-signed",
        external_tools: "None",
        known_limitations: "Vendor-specific WinPE or rescue layouts are not individually tested; the BCD store is not parsed",
    },
    MediaProfile {
        id: ProfileId::GenericHybrid,
        name: "Generic Hybrid Image",
        methods: &[RawWrite],
        architectures: ALL_ARCH,
        partition_schemes: "Preserved from image",
        filesystems: "Preserved from image",
        boot_requirements: "Valid MBR or GPT present in image",
        validation: "Partition table self-consistent and contained",
        target_requirements: "Capacity >= image size",
        verification: "Full read-back byte comparison + SHA-256",
        extraction_implemented: false,
        characteristics: "A hybrid image with a consistent partition table that is not recognised as Linux or Windows",
        bios_boot: "Preserved from the image: works only if the image itself carries BIOS boot code (hybrid MBR / isolinux). BootForge does not add any",
        uefi_boot: "Preserved from the image: works only if the image carries an EFI System Partition or a GPT the firmware can read",
        secure_boot: "Not assessed. Depends on whether the image ships Microsoft-signed loaders (for example shim); BootForge does not modify them",
        external_tools: "None",
        known_limitations: "Nothing is known about the contents; no compatibility is claimed beyond the partition table being consistent",
    },
];

pub fn profile(id: ProfileId) -> &'static MediaProfile {
    PROFILES
        .iter()
        .find(|p| p.id == id)
        .expect("registered profile")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recommendation {
    pub profile: Option<ProfileId>,
    pub method: Option<CreationMethod>,
    /// Methods this *build* can actually execute for the image.
    pub executable: bool,
    pub reasons: Vec<String>,
}

/// FAT32 cannot hold a file of 4 GiB or more.
const FAT32_LIMIT: u64 = 0xFFFF_FFFF;

fn largest_file_check(r: &ImageReport, reasons: &mut Vec<String>) -> bool {
    match r.tree.as_ref().and_then(|t| t.largest.as_ref()) {
        Some((path, size)) if *size >= FAT32_LIMIT => {
            reasons.push(format!(
                "{path} is {size} bytes, which FAT32 cannot store (limit 4 GiB - 1). Splitting a WIM needs wimlib, which this build does not include; NTFS/UEFI:NTFS media is not implemented either"
            ));
            false
        }
        _ => true,
    }
}

/// Whether this build can extract the Windows image onto FAT32, with the reasons either way.
fn windows_extraction_check(r: &ImageReport, reasons: &mut Vec<String>) -> bool {
    let Some(tree) = &r.tree else {
        reasons.push(match &r.tree_error {
            Some(e) => {
                format!("the image's file tree could not be read ({e}), so it cannot be extracted")
            }
            None => "the image's file tree could not be read, so it cannot be extracted".into(),
        });
        return false;
    };
    let mut ok = true;
    if r.arch.is_empty() {
        reasons.push(
            "no efi/boot/boot*.efi loader in the image: UEFI boot media cannot be built from it"
                .into(),
        );
        ok = false;
    }
    if r.windows.as_ref().is_some_and(|w| w.install_size_uncertain) {
        reasons.push("the install image size could not be established from a UDF tree".into());
        ok = false;
    }
    if !largest_file_check(r, reasons) {
        ok = false;
    }
    if ok {
        reasons.push(format!(
            "will extract {} files ({} bytes) from the {} tree onto a GPT disk with one FAT32 EFI System Partition",
            tree.files,
            tree.total_bytes,
            tree.fs.name()
        ));
        reasons.push("UEFI boot only: legacy BIOS boot is not provided by this method, and boot has not been tested".into());
    }
    ok
}

/// Conservative allow-list for non-hybrid Linux ISOs: the file layout must be one whose
/// UEFI loader is known to find its files without a matching volume label.
fn linux_extraction_check(r: &ImageReport, reasons: &mut Vec<String>) -> bool {
    let Some(tree) = &r.tree else {
        reasons.push("the ISO's file tree could not be read, so it cannot be extracted".into());
        return false;
    };
    let has = |m: &str| r.linux_markers.iter().any(|x| x == m);
    let mut ok = true;
    if r.arch.is_empty() {
        reasons.push(
            "no efi/boot/boot*.efi loader in the image: UEFI boot media cannot be built from it"
                .into(),
        );
        ok = false;
    }
    if tree.fs == crate::tree::FsKind::Iso9660 {
        reasons.push("only plain ISO9660 names are available (Rock Ridge names are not interpreted), so long file names would be mangled".into());
        ok = false;
    }
    let debian_family =
        has(".disk") && (has("casper") || has("live") || has("install.amd") || has("install.386"));
    if !debian_family {
        reasons.push("not a recognised Debian-family live/installer layout; other distributions locate their files by volume label or special loaders that BootForge cannot reproduce safely, so extraction is refused".into());
        ok = false;
    }
    if !largest_file_check(r, reasons) {
        ok = false;
    }
    if ok {
        reasons.push(format!(
            "Debian-family layout: will extract {} files ({} bytes) onto a GPT disk with one FAT32 EFI System Partition",
            tree.files, tree.total_bytes
        ));
        reasons.push("UEFI boot only; boot has not been tested".into());
    }
    ok
}

/// Outcome of the compatibility assessment. Derived only from what inspection actually found;
/// `boot_tested` is never part of it, because nothing here boots a drive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Compatibility {
    /// This build can create media from the image and its structure is what the method needs.
    Supported,
    /// This build can create media, but with stated limits (e.g. UEFI only).
    SupportedWithLimitations,
    /// The image is recognised, but this build cannot create usable media from it.
    Unsupported,
    /// The image is readable but could not be classified, so no claim is made.
    Unknown,
    /// The file is not a usable disk or ISO image (empty, no recognised structure, or an
    /// inconsistent partition table).
    InvalidImage,
}

impl Compatibility {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Supported => "SUPPORTED",
            Self::SupportedWithLimitations => "SUPPORTED_WITH_LIMITATIONS",
            Self::Unsupported => "UNSUPPORTED",
            Self::Unknown => "UNKNOWN",
            Self::InvalidImage => "INVALID_IMAGE",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Assessment {
    pub level: Compatibility,
    pub explanation: String,
}

/// Classify an inspected image. The explanation always says what was found.
pub fn assess(r: &ImageReport, rec: &Recommendation) -> Assessment {
    let a = |level, explanation: &str| Assessment {
        level,
        explanation: explanation.to_string(),
    };
    if r.size_bytes == 0 {
        return a(Compatibility::InvalidImage, "The file is empty.");
    }
    if r.container == Container::Unknown {
        return a(
            Compatibility::InvalidImage,
            "No ISO 9660, UDF or valid partition table structure was found, so this does not look like a disk or ISO image.",
        );
    }
    if r.container == Container::RawDisk && !r.raw_write_viable {
        return a(
            Compatibility::InvalidImage,
            "The image has a partition table that is inconsistent or extends past the end of the file; writing it would not produce the intended disk.",
        );
    }
    match (rec.executable, rec.method) {
        (true, Some(CreationMethod::RawWrite)) if r.warnings.is_empty() => a(
            Compatibility::Supported,
            "The image carries a valid partition table and will be copied block-for-block. Whether the result boots depends on the image and your computer; BootForge has not booted it.",
        ),
        (true, Some(CreationMethod::RawWrite)) => a(
            Compatibility::SupportedWithLimitations,
            "The image can be copied block-for-block, but inspection raised warnings (listed below). Boot has not been tested.",
        ),
        (true, Some(CreationMethod::IsoExtract)) => a(
            Compatibility::SupportedWithLimitations,
            "The files will be extracted to a new GPT disk with one FAT32 EFI System Partition. UEFI boot only (no legacy BIOS), and boot has not been tested.",
        ),
        (false, _) if rec.profile.is_some() => a(
            Compatibility::Unsupported,
            "The image is recognised, but this build cannot create usable media from it. The reasons are listed below.",
        ),
        (false, _) if recognised_bootable_without_strategy(r) => a(
            Compatibility::Unsupported,
            "This is a bootable image, but BootForge has no writing strategy for its layout. Nothing will be written. The image type shown above says what it is; it does not mean it can be written.",
        ),
        _ => a(
            Compatibility::Unknown,
            "The image is readable but could not be classified into a media profile, so no compatibility claim is made.",
        ),
    }
}

/// A readable image with boot entries or its own Windows boot files: it is bootable media, so "not classified"
/// would be the wrong thing to say when no strategy can write it.
fn recognised_bootable_without_strategy(r: &ImageReport) -> bool {
    matches!(r.container, Container::Iso9660 | Container::UdfOnly)
        && (r.iso.as_ref().is_some_and(|i| i.bios_boot || i.efi_boot)
            || !r.windows_boot_sets.is_empty())
}

/// Pick a profile and creation method from inspected structure only.
pub fn recommend(r: &ImageReport) -> Recommendation {
    let mut reasons = Vec::new();
    let mk = |profile, method, executable, reasons| Recommendation {
        profile,
        method,
        executable,
        reasons,
    };

    match (r.container, r.os) {
        (Container::Iso9660, OsFamily::Linux) if r.raw_write_viable => {
            reasons.push(
                "ISO carries a valid hybrid partition table; raw write preserves boot structures"
                    .into(),
            );
            mk(
                Some(ProfileId::LinuxHybridIso),
                Some(RawWrite),
                true,
                reasons,
            )
        }
        (Container::Iso9660, OsFamily::Linux) => {
            reasons.push("ISO is not hybrid; raw writing would not produce bootable media".into());
            let ok = linux_extraction_check(r, &mut reasons);
            mk(Some(ProfileId::LinuxIso), Some(IsoExtract), ok, reasons)
        }
        (Container::Iso9660 | Container::UdfOnly, OsFamily::Windows) => {
            let w = r.windows.as_ref();
            let recovery = w.is_some_and(|w| w.install_image.is_none());
            if r.raw_write_viable {
                reasons.push(
                    "Windows image has a valid partition table; raw write is possible".into(),
                );
                return mk(
                    Some(ProfileId::WindowsInstallIso),
                    Some(RawWrite),
                    true,
                    reasons,
                );
            }
            reasons.push(
                "Windows ISO has no hybrid partition table; raw writing would not boot".into(),
            );
            let ok = windows_extraction_check(r, &mut reasons);
            let id = if recovery {
                ProfileId::WindowsRecovery
            } else {
                ProfileId::WindowsInstallIso
            };
            mk(Some(id), Some(IsoExtract), ok, reasons)
        }
        (Container::RawDisk, _) if r.raw_write_viable => {
            reasons.push("raw disk image with valid partition table".into());
            let id = match (r.os, r.hybrid) {
                (OsFamily::Windows, _) => ProfileId::WindowsDiskImg,
                (OsFamily::Linux, _) => ProfileId::LinuxImg,
                _ => ProfileId::GenericHybrid,
            };
            mk(Some(id), Some(RawWrite), true, reasons)
        }
        (Container::Iso9660, OsFamily::Unknown)
            if r.raw_write_viable && r.hybrid != HybridKind::None =>
        {
            reasons.push("unclassified ISO with valid hybrid partition table".into());
            mk(
                Some(ProfileId::GenericHybrid),
                Some(RawWrite),
                true,
                reasons,
            )
        }
        _ => {
            reasons.push("image could not be classified into a supported media profile".into());
            if r.windows_boot_sets.iter().any(|s| !s.wims.is_empty()) {
                reasons.push("it carries its own Windows boot files and WIM images (a Windows PE style layout) that are not Windows Setup media; this build has no preparation method for that layout".into());
            }
            if r.container == Container::Iso9660 && !r.raw_write_viable {
                reasons
                    .push("ISO is not hybrid; raw writing would not produce bootable media".into());
            }
            mk(None, None, false, reasons)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inspect::testimg::*;
    use crate::inspect_image;
    use std::io::Cursor;

    fn rec(img: Vec<u8>) -> Recommendation {
        recommend(&inspect_image(&mut Cursor::new(img)).unwrap())
    }

    fn assess_of(img: Vec<u8>) -> Assessment {
        let r = inspect_image(&mut Cursor::new(img)).unwrap();
        assess(&r, &recommend(&r))
    }

    #[test]
    fn assessment_levels_follow_inspection() {
        // hybrid Linux ISO -> raw write, SUPPORTED
        let a = assess_of(build_iso(
            vec![dir("casper", vec![])],
            Some((true, false)),
            true,
            false,
        ));
        assert_eq!(a.level, Compatibility::Supported);
        assert!(a.explanation.contains("has not booted"));
        // recognised Linux ISO that cannot be made bootable by this build -> UNSUPPORTED
        let a = assess_of(build_iso(
            vec![dir("casper", vec![])],
            Some((true, false)),
            false,
            false,
        ));
        assert_eq!(a.level, Compatibility::Unsupported);
        // boot-loader files alone do not identify the OS, but it is bootable media BootForge cannot write
        let a = assess_of(build_iso(
            vec![dir("isolinux", vec![])],
            Some((true, false)),
            false,
            false,
        ));
        assert_eq!(a.level, Compatibility::Unsupported);
        assert!(a.explanation.contains("no writing strategy"));
        // an ISO with no boot entries and no boot files stays UNKNOWN
        let a = assess_of(build_iso(vec![dir("docs", vec![])], None, false, false));
        assert_eq!(a.level, Compatibility::Unknown);
        // empty and random files are INVALID_IMAGE
        let r = inspect_image(&mut Cursor::new(vec![0u8; 4096])).unwrap();
        assert_eq!(
            assess(&r, &recommend(&r)).level,
            Compatibility::InvalidImage
        );
    }

    #[test]
    fn compatibility_strings_are_the_five_contract_values() {
        let all = [
            Compatibility::Supported,
            Compatibility::SupportedWithLimitations,
            Compatibility::Unsupported,
            Compatibility::Unknown,
            Compatibility::InvalidImage,
        ];
        let s: Vec<_> = all.iter().map(|c| c.as_str()).collect();
        assert_eq!(
            s,
            [
                "SUPPORTED",
                "SUPPORTED_WITH_LIMITATIONS",
                "UNSUPPORTED",
                "UNKNOWN",
                "INVALID_IMAGE"
            ]
        );
    }

    #[test]
    fn registry_is_consistent() {
        assert_eq!(PROFILES.len(), 7);
        for p in PROFILES {
            assert!(!p.methods.is_empty());
            assert!(!p.name.is_empty());
        }
    }

    #[test]
    fn linux_hybrid_gets_raw() {
        let r = rec(build_iso(
            vec![dir("casper", vec![])],
            Some((true, false)),
            true,
            false,
        ));
        assert_eq!(r.profile, Some(ProfileId::LinuxHybridIso));
        assert_eq!(r.method, Some(CreationMethod::RawWrite));
        assert!(r.executable);
    }

    #[test]
    fn linux_nonhybrid_not_executable_never_raw() {
        let r = rec(build_iso(
            vec![dir("casper", vec![])],
            Some((true, false)),
            false,
            false,
        ));
        assert_eq!(r.method, Some(CreationMethod::IsoExtract));
        assert!(!r.executable);
        // 0.4.2: a boot-loader folder alone is not a Linux layout; still never writable, never raw
        let r = rec(build_iso(
            vec![dir("isolinux", vec![])],
            Some((true, false)),
            false,
            false,
        ));
        assert_eq!(r.profile, None);
        assert_ne!(r.method, Some(CreationMethod::RawWrite));
        assert!(!r.executable);
    }

    #[test]
    fn windows_never_gets_linux_profile() {
        let r = rec(build_iso(
            vec![
                file("bootmgr", 1),
                dir(
                    "sources",
                    vec![file("install.wim", 10), file("boot.wim", 10)],
                ),
            ],
            Some((true, true)),
            false,
            false,
        ));
        assert_eq!(r.profile, Some(ProfileId::WindowsInstallIso));
        assert_eq!(r.method, Some(CreationMethod::IsoExtract));
        assert!(!r.executable);
    }

    #[test]
    fn windows_recovery_detected() {
        let r = rec(build_iso(
            vec![
                file("bootmgr", 1),
                dir("sources", vec![file("boot.wim", 10)]),
            ],
            Some((true, false)),
            false,
            false,
        ));
        assert_eq!(r.profile, Some(ProfileId::WindowsRecovery));
    }

    #[test]
    fn unknown_is_rejected() {
        let r = rec(vec![7u8; 4096]);
        assert_eq!(r.profile, None);
        assert!(!r.executable);
    }
}
