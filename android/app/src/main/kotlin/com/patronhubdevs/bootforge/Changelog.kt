package com.patronhubdevs.bootforge

/** One release's notes. Empty sections are omitted when displayed. */
data class ReleaseNotes(
    val versionName: String,
    val newFeatures: List<String> = emptyList(),
    val improvements: List<String> = emptyList(),
    val bugFixes: List<String> = emptyList(),
    val performance: List<String> = emptyList(),
    val security: List<String> = emptyList(),
) {
    /** Section title to items, only for sections that have items, in a fixed order. */
    fun sections(): List<Pair<String, List<String>>> = listOf(
        "New features" to newFeatures,
        "Improvements" to improvements,
        "Bug fixes" to bugFixes,
        "Performance" to performance,
        "Security" to security,
    ).filter { it.second.isNotEmpty() }
}

/**
 * Version-specific release notes. Add a new entry for every release; never edit an old entry to describe
 * newer behaviour. The About screen shows only the entry whose versionName equals the installed version.
 */
object Changelog {
    val releases: List<ReleaseNotes> = listOf(
        ReleaseNotes(
            versionName = "0.9.2",
            newFeatures = listOf(
                "Battery check before writing: BootForge reads the phone's real battery level and charging state before an image write or a capacity test.",
                "25% or more: writing is allowed. 10% to 24%: a warning dialog explains the risk and lets you continue or cancel. Below 10%: a new write is blocked until the phone is charged.",
                "A small Battery panel on the confirmation screens shows the level, the charging state and the safety status.",
            ),
            improvements = listOf(
                "The battery is read again immediately before the write starts, so a level that dropped while the dialog was open is caught.",
                "If the battery runs low during a write, a notice appears on the progress screen. BootForge never stops a running write because of the battery; the existing Cancel button is unchanged.",
                "A connected charger is shown but never assumed to be enough to power the USB drive. The check lowers the risk of a mid-write shutdown; it does not prevent every cause of USB corruption.",
            ),
        ),
        ReleaseNotes(
            versionName = "0.9.1",
            newFeatures = listOf(
                "About > Open Source Licenses: BootForge's MIT licence and the licences and copyright notices of the libraries it uses.",
            ),
            improvements = listOf(
                "BootForge's own source code is now licensed under the MIT License (Copyright 2026 PatronHubDevs IT Services). Third-party libraries keep their own licences.",
                "The copyright line in About no longer says \"All rights reserved\".",
            ),
        ),
        ReleaseNotes(
            versionName = "0.9.0",
            newFeatures = listOf(
                "Left navigation: a persistent sidebar on tablets and wide windows, a navigation drawer on phones, with a clear active marker.",
                "New Dashboard: USB connection, selected drive and capacity, selected ISO with detected type and compatibility, the last operation, and the latest verification result.",
                "Quick actions: Select ISO, Write USB, Inspect ISO, Verify USB.",
                "USB Capacity Check card in Tools.",
            ),
            improvements = listOf(
                "Every dashboard value comes from the app's real state. Nothing is sample data. BootForge keeps only the most recent operation, and the dashboard says so.",
                "While a write or capacity test runs, navigation is locked so the progress screen cannot be left by accident.",
                "A finished operation's report can be postponed from the sidebar and reopened from the Dashboard.",
            ),
        ),
        ReleaseNotes(
            versionName = "0.8.0",
            newFeatures = listOf(
                "Tools screen with six practical tools.",
                "ISO Inspector: file system, boot entries, BIOS/UEFI indicators, Windows and Linux indicators, WIM files, classification and why a structure is unsupported.",
                "ISO Checksum Verifier: SHA-256, SHA-1 and MD5 streamed in pieces, with an expected-value field that reports MATCH or MISMATCH.",
                "USB Speed Test: read speed straight from the drive, and write speed through one temporary file that is always deleted.",
                "USB Partition Inspector: read-only MBR/GPT, file systems, sizes, EFI System Partition and boot files.",
                "Boot Media Verifier: compares a drive with its source image and checks boot files. It never claims a drive boots.",
            ),
            improvements = listOf(
                "USB Checker now shows the USB vendor:product ID and connection status, and clears results when the drive is unplugged.",
            ),
            security = listOf(
                "Every new tool is read-only except the write-speed test, which creates and deletes a single new file and never opens existing files.",
            ),
        ),
        ReleaseNotes(
            versionName = "0.7.0",
            newFeatures = listOf(
                "Check USB drive capacity: tests whether a drive really stores the size it reports. Fake or counterfeit drives often claim a large size but lose or corrupt data past their real size.",
                "A Quick test (about 256 MiB spread over the drive) and a Full test (every block, which also shows the real size).",
                "The result states what it does and does not prove. A clean quick test is not proof, and the test cannot tell whether the brand on a drive is genuine.",
                "Warning signs are listed separately and labelled as hints, for example a drive that reports no serial number.",
            ),
            improvements = listOf(
                "Drives that report no serial number can be capacity-tested even though they cannot be written to. The test still needs the same typed confirmation and erases the drive.",
            ),
            security = listOf(
                "The capacity test uses the same safeguards as a write: typed confirmation bound to the exact drive, identity re-check, write-protect refusal, one destructive operation at a time.",
            ),
        ),
        ReleaseNotes(
            versionName = "0.6.0",
            newFeatures = listOf(
                "A light theme and a dark theme. BootForge now follows your phone's setting.",
                "Image and drive panels on the home screen show a status label (for example SUPPORTED or ELIGIBLE), and the Review and create button explains what is missing when it is unavailable.",
                "Screens now fit behind the status and navigation bars correctly on Android 15.",
            ),
            bugFixes = listOf(
                "Long labels and values in information rows now wrap instead of squeezing each other.",
                "The selected drive is announced as selected, not only highlighted.",
                "The verification switch can be toggled by tapping its whole row.",
            ),
        ),
        ReleaseNotes(
            versionName = "0.5.1",
            bugFixes = listOf(
                "A second start request can no longer stop the write service while a write is running.",
                "The notification permission prompt is no longer shown again every time the screen is recreated.",
                "Screens stop updating while the app is in the background.",
                "The selected image is opened only just before the write starts, so it cannot be left open if startup fails.",
            ),
        ),
        ReleaseNotes(
            versionName = "0.5.0",
            newFeatures = listOf(
                "The image check now shows, in separate panels: what the image is, whether BootForge can write it, what the prepared drive would provide for BIOS and UEFI, and what has been verified. A recognised image type no longer looks like a promise that it can be written.",
                "BootForge now names the writing strategy it would use and, for layouts it cannot handle yet (such as Windows PE rescue discs), says which missing strategy they need and why it is not in this version.",
                "Images can now show several boot environments at once, for example a Windows boot manager together with a GRUB menu.",
            ),
            bugFixes = listOf(
                "Fixed the confusing \"could not be classified\" message for bootable images that BootForge simply cannot write.",
            ),
        ),
        ReleaseNotes(
            versionName = "0.4.2",
            bugFixes = listOf(
                "Rescue discs that combine Windows PE and a GRUB boot menu (such as Sergei Strelec) are no longer labelled Linux. They are now shown as rescue media, with the Windows boot files and the GRUB menu listed as evidence.",
                "A boot loader folder such as boot/grub or isolinux on its own no longer makes BootForge call an image Linux.",
                "Windows image files outside the sources folder are now read too, and the check says whether an image is marked bootable.",
                "Nothing about what BootForge will write has changed: images without a hybrid partition table are still refused.",
            ),
        ),
        ReleaseNotes(
            versionName = "0.4.1",
            bugFixes = listOf(
                "Fixed a build error in 0.4.0 that kept the new image-classification panel from being built. No other change.",
            ),
        ),
        ReleaseNotes(
            versionName = "0.4.0",
            newFeatures = listOf(
                "The image check now explains what it found: the kind of image (hybrid, Windows installer, Windows PE, rescue, non-hybrid), how confident it is, and the evidence it is based on.",
                "Windows install images are read for their header details (image count and compression).",
                "A new panel shows what the chosen method provides for BIOS, UEFI and Secure Boot, and what it cannot do.",
            ),
            improvements = listOf(
                "Names such as Linux Mint or Windows Server are shown only as hints from the image label, never as proof.",
            ),
        ),
        ReleaseNotes(
            versionName = "0.3.7",
            improvements = listOf(
                "Build tooling: clearer messages when the native libraries or the verifier script are missing, and a warning when the APK would lack an ABI. No app behaviour changed.",
            ),
        ),
        ReleaseNotes(
            versionName = "0.3.6",
            bugFixes = listOf(
                "Build tooling: fixed a build-script compile error introduced in 0.3.5. No app behaviour changed.",
            ),
        ),
        ReleaseNotes(
            versionName = "0.3.5",
            bugFixes = listOf(
                "Build tooling: removed a spurious error message that appeared during native library verification. The verification itself was not affected.",
            ),
        ),
        ReleaseNotes(
            versionName = "0.3.4",
            security = listOf(
                "Release signing checks are stricter: an empty keystore file is rejected with a clear message, and stray spaces in keystore.properties values no longer cause a confusing failure.",
            ),
        ),
        ReleaseNotes(
            versionName = "0.3.3",
            bugFixes = listOf(
                "Build process only; the app behaves as in 0.3.2. The Android lint check no longer fails on the write service's foreground-service declaration.",
            ),
        ),
        ReleaseNotes(
            versionName = "0.3.2",
            improvements = listOf(
                "Build process only; the app behaves as in 0.3.1. Debug builds, tests and lint no longer require release signing credentials; release builds still do.",
            ),
        ),
        ReleaseNotes(
            versionName = "0.3.1",
            newFeatures = listOf(
                "Settings screen with Help and limits, Diagnostics and About.",
                "New app icon.",
                "About follows the official PatronHubDevs standard: application, device and technology information, what's new for this version, and the official publisher website.",
            ),
            improvements = listOf(
                "The help text (supported formats, USB requirements, limits, safety, troubleshooting, privacy) moved to Settings, Help and limits.",
            ),
        ),
        ReleaseNotes(
            versionName = "0.3.0",
            newFeatures = listOf(
                "Every image is assessed as Supported, Supported with limitations, Unsupported, Unknown or Invalid, with an explanation.",
                "Shareable diagnostic report that leaves out the drive serial number and the image name.",
            ),
            improvements = listOf(
                "The writing screen shows bytes written, measured rate, elapsed time, an ETA once enough data exists, and whether the drive is still connected.",
                "The result screen distinguishes: written and verified, written but not verified, verification failed, failed, interrupted and cancelled. Only a verified write is shown in green.",
                "Errors explain what failed, what is known, the state of the drive and what to do next.",
            ),
            bugFixes = listOf(
                "A late progress update can no longer turn a finished operation back into a running one.",
            ),
            security = listOf(
                "The drive's write-protect state is read before writing; a write-protected drive is refused before any data is written.",
            ),
        ),
        ReleaseNotes(
            versionName = "0.2.0",
            newFeatures = listOf(
                "Create bootable media from Windows install ISOs (UEFI, files under 4 GiB) and allow-listed Debian-family ISOs by extracting them to a new GPT disk with a FAT32 partition.",
                "Reads UDF, Joliet and ISO 9660 images.",
                "Application information screen.",
            ),
            improvements = listOf(
                "Verification re-reads the drive and compares it with the source; the result says whether it was verified.",
            ),
            security = listOf(
                "Drives without a serial number are refused; the confirmation is bound to the drive's identity, capacity and the chosen method.",
                "The write is recorded durably before it starts and is never resumed automatically.",
            ),
        ),
    )

    /** Notes for exactly this version, or null. Never falls back to another release. */
    fun forVersion(versionName: String?): ReleaseNotes? = releases.firstOrNull { it.versionName == versionName }
}
