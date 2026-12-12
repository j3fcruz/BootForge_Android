//! Write-strategy registry and evidence-based selection.
//!
//! A *strategy* is a way of turning an image into bootable media. Every strategy declares what it accepts,
//! what it produces, which firmware it targets, its limits and how its result must be validated.
//!
//! Selection never uses a product name. It looks at the inspected structure only, and it is a *view* over
//! [`crate::profile::recommend`]: it cannot make an image writable that `recommend` refused, and it never
//! falls back to a different strategy when the chosen one is not usable ("no silent fallback").
//! Strategies this build does not implement are still listed, with the reason, so an image that would need
//! one is explained instead of being mis-handled by a strategy that cannot boot it.

use crate::inspect::{Container, ImageReport, OsFamily};
use crate::profile::{CreationMethod, Recommendation};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StrategyId {
    RawImageWrite,
    LinuxEfiExtract,
    WindowsEfiExtract,
    WindowsPeNtfsChain,
    GrubUefiChain,
    WimSplitFat32,
}

impl StrategyId {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::RawImageWrite => "RAW_IMAGE_WRITE",
            Self::LinuxEfiExtract => "LINUX_EFI_EXTRACT",
            Self::WindowsEfiExtract => "WINDOWS_EFI_EXTRACT",
            Self::WindowsPeNtfsChain => "WINDOWS_PE_NTFS_CHAIN",
            Self::GrubUefiChain => "GRUB_UEFI_CHAIN",
            Self::WimSplitFat32 => "WIM_SPLIT_FAT32",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Implementation {
    /// Code exists and is covered by synthetic-image tests. It says nothing about a real boot.
    Implemented,
    /// Not in this build. Listed so the reason an image cannot be written is explicit.
    NotImplemented,
}

impl Implementation {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Implemented => "IMPLEMENTED",
            Self::NotImplemented => "NOT_IMPLEMENTED",
        }
    }
}

/// The contract every strategy declares.
#[derive(Debug, Clone, Copy)]
pub struct Strategy {
    pub id: StrategyId,
    pub name: &'static str,
    pub implementation: Implementation,
    pub supported_inputs: &'static str,
    pub output_layout: &'static str,
    pub firmware: &'static str,
    pub known_limitations: &'static str,
    pub validation: &'static str,
    /// For strategies that are not implemented: what stands in the way.
    pub blocked_by: Option<&'static str>,
}

pub const STRATEGIES: &[Strategy] = &[
    Strategy {
        id: StrategyId::RawImageWrite,
        name: "Raw image write",
        implementation: Implementation::Implemented,
        supported_inputs: "An ISO or disk image whose own MBR/GPT is consistent and lies inside the image (hybrid).",
        output_layout: "Byte-for-byte copy; the image's partition table and boot structures are preserved.",
        firmware: "Whatever the image itself provides (BIOS, UEFI or both). Not evaluated by BootForge.",
        known_limitations: "No persistence. The drive shows the image's size; the rest of the drive is unused.",
        validation: "Read back and compare every block; short writes are errors.",
        blocked_by: None,
    },
    Strategy {
        id: StrategyId::LinuxEfiExtract,
        name: "Linux files to a UEFI partition",
        implementation: Implementation::Implemented,
        supported_inputs: "A non-hybrid Debian-family live/installer ISO (.disk marker plus casper, live or installer folders), a file tree with long names (UDF; plain ISO9660 names are refused) and files below 4 GiB.",
        output_layout: "GPT with one FAT32 EFI System Partition holding the extracted files.",
        firmware: "UEFI only. No legacy BIOS boot.",
        known_limitations: "Other distributions find their files by volume label or special loaders, so they are refused.",
        validation: "Every extracted file is read back and compared.",
        blocked_by: None,
    },
    Strategy {
        id: StrategyId::WindowsEfiExtract,
        name: "Windows files to a UEFI partition",
        implementation: Implementation::Implemented,
        supported_inputs: "Windows Setup media (sources folder, bootmgr or EFI Microsoft boot files) with every file below 4 GiB.",
        output_layout: "GPT with one FAT32 EFI System Partition holding the extracted files.",
        firmware: "UEFI only. No legacy BIOS boot.",
        known_limitations: "install.wim of 4 GiB or more is refused (splitting is not implemented). Windows PE rescue layouts outside sources/ are not handled by this strategy.",
        validation: "Every extracted file is read back and compared.",
        blocked_by: None,
    },
    Strategy {
        id: StrategyId::WindowsPeNtfsChain,
        name: "Windows PE rescue media (NTFS + UEFI:NTFS chain)",
        implementation: Implementation::NotImplemented,
        supported_inputs: "A Windows PE rescue image carrying its own boot manager, BCD and WIM files, without a hybrid partition table.",
        output_layout: "An NTFS data partition plus a small FAT boot partition that chains to it.",
        firmware: "UEFI (BIOS would need a separate boot-sector step).",
        known_limitations: "Not every Windows PE image works from NTFS; each needs a real boot test.",
        validation: "Read-back of every file plus a physical boot test.",
        blocked_by: Some("needs an NTFS formatter and writer and a UEFI:NTFS loader. No permissive-licence NTFS writer is available, and the loader is GPL-licensed. BootForge currently bundles no GPL code."),
    },
    Strategy {
        id: StrategyId::GrubUefiChain,
        name: "GRUB / UEFI boot chain",
        implementation: Implementation::NotImplemented,
        supported_inputs: "A non-hybrid bootable ISO whose GRUB menu and files can be located without the original volume label.",
        output_layout: "FAT32 EFI System Partition with a signed or unsigned GRUB EFI binary and a rewritten configuration.",
        firmware: "UEFI. Secure Boot only if the whole chain is signed by a trusted key.",
        known_limitations: "Configuration paths and labels differ for every distribution; each family needs its own tested rule.",
        validation: "Configuration path check, read-back, physical boot test.",
        blocked_by: Some("needs per-family boot-configuration rewriting and a boot test for each family, which cannot be done without real hardware and the real images."),
    },
    Strategy {
        id: StrategyId::WimSplitFat32,
        name: "Large Windows image (WIM split for FAT32)",
        implementation: Implementation::NotImplemented,
        supported_inputs: "Windows Setup media whose install.wim or install.esd is 4 GiB or more.",
        output_layout: "FAT32 with install.swm parts (or an NTFS partition) next to the other Windows files.",
        firmware: "UEFI.",
        known_limitations: "ESD (LZMS) images cannot be split without recompressing.",
        validation: "Part headers checked, read-back, then a real Windows Setup run.",
        blocked_by: Some("needs a WIM splitter. wimlib is GPL/LGPL-licensed and cannot be fetched or tested in the build environment."),
    },
];

pub fn strategy(id: StrategyId) -> &'static Strategy {
    STRATEGIES
        .iter()
        .find(|s| s.id == id)
        .expect("every StrategyId is registered")
}

/// What one strategy has to say about one inspected image.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub id: StrategyId,
    /// The image's structure matches what this strategy takes as input.
    pub applies: bool,
    /// The strategy applies, is implemented and the safety checks passed: BootForge would run it.
    pub usable: bool,
    pub why: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Selection {
    /// Set only when exactly one strategy is usable.
    pub selected: Option<StrategyId>,
    pub candidates: Vec<Candidate>,
}

impl Selection {
    /// A strategy that matches the image's structure but is not in this build (so it explains the refusal).
    pub fn missing_strategies(&self) -> impl Iterator<Item = &Candidate> {
        self.candidates.iter().filter(|c| {
            c.applies && strategy(c.id).implementation == Implementation::NotImplemented
        })
    }
}

fn has_pe_layout(r: &ImageReport) -> bool {
    r.windows_boot_sets.iter().any(|s| !s.wims.is_empty())
}

/// Evaluate every strategy against the image. `rec` is the engine's recommendation; selection follows it.
pub fn select(r: &ImageReport, rec: &Recommendation) -> Selection {
    let raw_chosen = rec.executable && rec.method == Some(CreationMethod::RawWrite);
    let extract_chosen = rec.executable && rec.method == Some(CreationMethod::IsoExtract);
    let iso = matches!(r.container, Container::Iso9660 | Container::UdfOnly);
    let mut out: Vec<Candidate> = Vec::new();

    // Raw write
    {
        let applies = r.raw_write_viable;
        let mut why = vec![];
        if applies {
            why.push("the image's own partition table is consistent and inside the image".into());
        } else if iso {
            why.push(
                "the image has no usable hybrid partition table, so a block copy would not boot"
                    .into(),
            );
        } else {
            why.push("the image has no consistent partition table to preserve".into());
        }
        out.push(Candidate {
            id: StrategyId::RawImageWrite,
            applies,
            usable: applies && raw_chosen,
            why,
        });
    }

    // Linux extraction
    {
        let applies = iso && !r.raw_write_viable && r.os == OsFamily::Linux;
        let usable = applies && extract_chosen;
        let why = if applies {
            rec.reasons.clone()
        } else {
            vec!["not a non-hybrid image with a Linux distribution layout".into()]
        };
        out.push(Candidate {
            id: StrategyId::LinuxEfiExtract,
            applies,
            usable,
            why,
        });
    }

    // Windows extraction
    {
        let applies = iso && !r.raw_write_viable && r.os == OsFamily::Windows;
        let usable = applies && extract_chosen;
        let why = if applies {
            rec.reasons.clone()
        } else {
            vec!["not a non-hybrid Windows Setup image".into()]
        };
        out.push(Candidate {
            id: StrategyId::WindowsEfiExtract,
            applies,
            usable,
            why,
        });
    }

    // Not implemented: Windows PE rescue chain
    {
        let applies = iso && !r.raw_write_viable && has_pe_layout(r);
        out.push(Candidate {
            id: StrategyId::WindowsPeNtfsChain,
            applies,
            usable: false,
            why: vec![if applies {
                "the image carries its own Windows boot manager, BCD and WIM files and has no hybrid table: this is the layout this strategy is for".to_string()
            } else {
                "no self-contained Windows PE boot set without a hybrid table".to_string()
            }],
        });
    }

    // Not implemented: GRUB chain
    {
        let boot_entries = r.iso.as_ref().is_some_and(|i| i.bios_boot || i.efi_boot);
        let grub = r.linux_markers.iter().any(|m| m == "boot/grub");
        let applies = iso && !r.raw_write_viable && boot_entries && grub;
        out.push(Candidate {
            id: StrategyId::GrubUefiChain,
            applies,
            usable: false,
            why: vec![if applies {
                "a non-hybrid bootable ISO with a GRUB menu: a chain would have to rebuild its boot configuration".to_string()
            } else {
                "no GRUB menu in a non-hybrid bootable image".to_string()
            }],
        });
    }

    // Not implemented: WIM split
    {
        let applies = r
            .windows
            .as_ref()
            .is_some_and(|w| w.install_exceeds_fat32 && w.install_image.is_some());
        out.push(Candidate {
            id: StrategyId::WimSplitFat32,
            applies,
            usable: false,
            why: vec![if applies {
                "the Windows install image is 4 GiB or larger and cannot be stored on FAT32 as one file".to_string()
            } else {
                "the Windows install image (if any) fits in FAT32".to_string()
            }],
        });
    }

    let usable: Vec<StrategyId> = out.iter().filter(|c| c.usable).map(|c| c.id).collect();
    Selection {
        selected: if usable.len() == 1 {
            Some(usable[0])
        } else {
            None
        },
        candidates: out,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_strategy_declares_its_contract_and_unimplemented_ones_say_why() {
        assert_eq!(STRATEGIES.len(), 6);
        for s in STRATEGIES {
            for (k, v) in [
                ("inputs", s.supported_inputs),
                ("layout", s.output_layout),
                ("firmware", s.firmware),
                ("limits", s.known_limitations),
                ("validation", s.validation),
            ] {
                assert!(!v.trim().is_empty(), "{} has no {k}", s.name);
            }
            assert_eq!(
                s.implementation == Implementation::NotImplemented,
                s.blocked_by.is_some(),
                "{}",
                s.name
            );
            assert_eq!(strategy(s.id).id, s.id);
        }
        let mut ids: Vec<_> = STRATEGIES.iter().map(|s| s.id.as_str()).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), STRATEGIES.len());
    }

    #[test]
    fn no_unimplemented_strategy_is_ever_usable() {
        // structural guarantee used by the matrix tests as well
        for s in STRATEGIES
            .iter()
            .filter(|s| s.implementation == Implementation::NotImplemented)
        {
            assert!(s.blocked_by.is_some());
        }
    }

    // ---- Synthetic strategy matrix -----------------------------------------------------------
    // Every row is built from a synthetic image. None of this is a real-world compatibility claim.
    use crate::inspect::testimg::*;
    use crate::{inspect_image, recommend};
    use std::io::Cursor;

    fn pad(mut img: Vec<u8>) -> Vec<u8> {
        let need = 1000 * 2048 + 8192;
        if img.len() < need {
            img.resize(need, 0);
        }
        img
    }

    fn sel(img: Vec<u8>) -> (ImageReport, Recommendation, Selection) {
        let r = inspect_image(&mut Cursor::new(pad(img))).unwrap();
        let rec = recommend(&r);
        let s = select(&r, &rec);
        (r, rec, s)
    }

    fn cand(s: &Selection, id: StrategyId) -> &Candidate {
        s.candidates.iter().find(|c| c.id == id).unwrap()
    }

    fn invariants(name: &str, rec: &Recommendation, s: &Selection) {
        let usable: Vec<_> = s.candidates.iter().filter(|c| c.usable).collect();
        assert!(usable.len() <= 1, "{name}: several strategies usable");
        assert_eq!(
            s.selected.is_some(),
            rec.executable,
            "{name}: selection must equal recommend()"
        );
        for c in &s.candidates {
            if c.usable {
                assert!(c.applies, "{name}");
                assert_eq!(
                    strategy(c.id).implementation,
                    Implementation::Implemented,
                    "{name}"
                );
            }
            assert!(!c.why.is_empty(), "{name}: {:?} has no explanation", c.id);
        }
        if let Some(id) = s.selected {
            match rec.method {
                Some(CreationMethod::RawWrite) => {
                    assert_eq!(id, StrategyId::RawImageWrite, "{name}")
                }
                Some(CreationMethod::IsoExtract) => {
                    assert_ne!(id, StrategyId::RawImageWrite, "{name}")
                }
                None => panic!("{name}: selected without a method"),
            }
        }
    }

    fn rescue_nonhybrid() -> Vec<Node> {
        vec![
            file("bootmgr", 1),
            dir("efi", vec![dir("boot", vec![file("bootx64.efi", 1)])]),
            dir(
                "sstr",
                vec![
                    file("bootmgr", 1),
                    file("bcd", 1),
                    file("boot.sdi", 1),
                    file("pe.wim", 4096),
                ],
            ),
            dir("boot", vec![dir("grub", vec![file("grub.cfg", 1)])]),
        ]
    }

    #[test]
    fn matrix_linux_hybrid_uses_raw_write() {
        let (_, rec, s) = sel(build_iso(
            vec![dir("casper", vec![])],
            Some((true, true)),
            true,
            false,
        ));
        invariants("linux hybrid", &rec, &s);
        assert_eq!(s.selected, Some(StrategyId::RawImageWrite));
        assert!(cand(&s, StrategyId::RawImageWrite).usable);
    }

    #[test]
    fn matrix_linux_non_hybrid_without_a_known_layout_is_refused_not_redirected() {
        let (r, rec, s) = sel(build_iso(
            vec![
                dir("casper", vec![]),
                dir("efi", vec![dir("boot", vec![file("bootx64.efi", 1)])]),
            ],
            Some((true, true)),
            false,
            false,
        ));
        invariants("linux non-hybrid", &rec, &s);
        assert_eq!(r.os, OsFamily::Linux);
        assert!(cand(&s, StrategyId::LinuxEfiExtract).applies);
        assert_eq!(s.selected, None, "no silent fallback to another strategy");
        assert!(!cand(&s, StrategyId::RawImageWrite).applies);
    }

    #[test]
    fn matrix_windows_installer_applies_windows_extraction_only() {
        let (r, rec, s) = sel(build_iso(
            vec![
                file("bootmgr", 1),
                dir("boot", vec![file("bcd", 1)]),
                dir("efi", vec![dir("boot", vec![file("bootx64.efi", 1)])]),
                dir(
                    "sources",
                    vec![
                        file("boot.wim", 10),
                        file("install.wim", 10),
                        file("setup.exe", 1),
                    ],
                ),
            ],
            Some((true, true)),
            false,
            false,
        ));
        invariants("windows installer", &rec, &s);
        assert_eq!(r.os, OsFamily::Windows);
        assert!(cand(&s, StrategyId::WindowsEfiExtract).applies);
        assert!(!cand(&s, StrategyId::LinuxEfiExtract).applies);
        assert!(!cand(&s, StrategyId::WindowsPeNtfsChain).applies);
        assert!(!cand(&s, StrategyId::WimSplitFat32).applies);
    }

    #[test]
    fn matrix_large_wim_needs_the_missing_split_strategy_and_is_refused() {
        let (_, rec, s) = sel(build_iso(
            vec![
                file("bootmgr", 1),
                dir("efi", vec![dir("boot", vec![file("bootx64.efi", 1)])]),
                dir(
                    "sources",
                    vec![file("boot.wim", 10), file("install.wim", 0xFFFF_FFFF)],
                ),
            ],
            Some((true, true)),
            false,
            false,
        ));
        invariants("large wim", &rec, &s);
        assert!(cand(&s, StrategyId::WimSplitFat32).applies);
        assert!(!cand(&s, StrategyId::WimSplitFat32).usable);
        assert_eq!(s.selected, None);
        assert!(s
            .missing_strategies()
            .any(|c| c.id == StrategyId::WimSplitFat32));
        assert!(!rec.executable);
    }

    #[test]
    fn matrix_strelec_style_rescue_disc_needs_unimplemented_strategies_and_is_refused() {
        let (_, rec, s) = sel(build_iso(
            rescue_nonhybrid(),
            Some((true, true)),
            false,
            false,
        ));
        invariants("strelec layout", &rec, &s);
        assert_eq!(s.selected, None);
        assert!(cand(&s, StrategyId::WindowsPeNtfsChain).applies);
        assert!(cand(&s, StrategyId::GrubUefiChain).applies);
        assert!(!cand(&s, StrategyId::RawImageWrite).applies);
        assert!(!cand(&s, StrategyId::LinuxEfiExtract).applies);
        assert!(!cand(&s, StrategyId::WindowsEfiExtract).applies);
        let missing: Vec<_> = s.missing_strategies().map(|c| c.id).collect();
        assert_eq!(
            missing,
            vec![StrategyId::WindowsPeNtfsChain, StrategyId::GrubUefiChain]
        );
    }

    #[test]
    fn matrix_grub_rescue_disc_without_windows_files() {
        let (_, rec, s) = sel(build_iso(
            vec![dir("boot", vec![dir("grub", vec![file("grub.cfg", 1)])])],
            Some((true, true)),
            false,
            false,
        ));
        invariants("grub rescue", &rec, &s);
        assert!(cand(&s, StrategyId::GrubUefiChain).applies);
        assert!(!cand(&s, StrategyId::WindowsPeNtfsChain).applies);
        assert_eq!(s.selected, None);
    }

    #[test]
    fn matrix_uefi_only_and_bios_only_hybrid_images_are_raw_written_and_firmware_is_not_judged() {
        for (name, boot) in [
            ("uefi-only", (false, true)),
            ("bios-only", (true, false)),
            ("both", (true, true)),
        ] {
            let (_, rec, s) = sel(build_iso(
                vec![dir("casper", vec![])],
                Some(boot),
                true,
                false,
            ));
            invariants(name, &rec, &s);
            assert_eq!(s.selected, Some(StrategyId::RawImageWrite), "{name}");
        }
    }

    #[test]
    fn matrix_damaged_inputs_select_nothing() {
        // random bytes, zero length and a truncated ISO
        let junk: Vec<u8> = (0..70_000u32)
            .map(|i| (i.wrapping_mul(2654435761) >> 13) as u8)
            .collect();
        for (name, data) in [
            ("random", junk),
            ("zeros", vec![0u8; 4096]),
            ("truncated", {
                let mut v = build_iso(vec![dir("casper", vec![])], Some((true, true)), true, false);
                v.truncate(17 * 2048);
                v
            }),
        ] {
            let r = inspect_image(&mut Cursor::new(data)).unwrap();
            let rec = recommend(&r);
            let s = select(&r, &rec);
            assert_eq!(s.selected.is_some(), rec.executable, "{name}");
            assert!(
                !s.candidates.iter().any(|c| c.usable && !c.applies),
                "{name}"
            );
        }
    }

    #[test]
    fn selection_ignores_names_and_never_changes_the_recommendation() {
        let img = pad(build_iso(
            rescue_nonhybrid(),
            Some((true, true)),
            false,
            false,
        ));
        let mut r = inspect_image(&mut Cursor::new(img)).unwrap();
        let before = recommend(&r);
        let a = select(&r, &before);
        r.iso.as_mut().unwrap().volume_id = "ubuntu-24.04-desktop".into();
        assert_eq!(recommend(&r), before);
        assert_eq!(select(&r, &recommend(&r)), a);
    }
}
