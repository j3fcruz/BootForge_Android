# PatronHubDevs BootForge

**CREATE. WRITE. VERIFY. BOOT.** — publisher: PatronHubDevs IT Services · https://patronhubdevs.com

A bootable-USB creation engine with one authoritative Rust core, a Linux/Windows CLI, and an Android app
(`com.patronhubdevs.bootforge`) that talks to USB mass-storage drives directly over USB OTG, without root.
It is an independent, Rufus-*inspired* workflow (pick image → pick drive → analyse → confirm → write →
verify); it contains no Rufus code, text or branding.

> **Status: development build 0.2.0 — source complete, NOT a release candidate, NOT production-ready.**
> The engine is tested against software models and loop devices only. The APK has never been built here and
> nothing has been run on a phone or a physical USB drive. No telemetry, ads, accounts, cloud or AI of any kind.
> See [COMPATIBILITY.md](COMPATIBILITY.md) and [HARDWARE-TEST-MATRIX.md](HARDWARE-TEST-MATRIX.md).

## What it can create

| Image | Method | Result |
|---|---|---|
| Hybrid ISO / disk image (Linux, tools, many others) | **Raw write** | exact copy, read-back compared byte-for-byte, SHA-256 |
| Windows installation ISO, every file < 4 GiB | **Extraction** | new GPT + one FAT32 EFI System Partition, files copied from the ISO's UDF tree, FAT32 re-parsed and every file re-hashed. **UEFI only.** |
| Debian-family live/installer ISO that is not hybrid (allow-listed layout, UEFI loader present) | **Extraction** | same layout as above. **UEFI only.** |
| Windows ISO whose `install.wim` is ≥ 4 GiB | — | **refused** with an explanation: splitting needs wimlib, which this build does not include ([WIMLIB-EVALUATION.md](WIMLIB-EVALUATION.md)) |
| Any other non-hybrid ISO, unknown images | — | **refused** |

Verification proves the written bytes/files match the source. It does **not** prove that a particular
computer boots the drive — boot has not been tested on any machine. Reports say `UNVERIFIED` when verification is off.

## What it deliberately does not do

NTFS / UEFI:NTFS media · legacy-BIOS boot code for extracted media · WIM splitting · USB Attached SCSI (UAS) ·
ESD handling · Secure Boot claims · desktop GUI (a CLI is provided) · resume of interrupted writes (never automatic).

## Verified vs. unverified (honest summary)

| Area | State |
|---|---|
| Rust engine: safety, image reading (ISO9660/Joliet/UDF), GPT + FAT32 writers, verification, raw + extract orchestration | implemented; **139 Rust tests pass**, FAT32/GPT also cross-checked with libblkid and pyfatfs |
| USB Bulk-Only + SCSI | implemented; tested against a software BOT target only |
| JNI bridge | tested under a real JVM with a Java-side BOT target (fd ownership, cancel, invalid input) |
| Android app | Kotlin logic unit-tested on a JVM; Android-dependent code type-checked against hand-written stubs; **Compose UI, service, manifest never compiled; APK never built** |
| Windows adapter | type-checked only; never built or run on Windows |
| Physical USB drives, boot tests (QEMU/OVMF or hardware) | **not performed** |

## Quick start (Linux CLI)

```sh
cargo build --release -p bootforge-cli
./target/release/bootforge inspect image.iso
./target/release/bootforge list
sudo ./target/release/bootforge write image.iso /dev/sdX --unmount   # prints the exact phrase to type
```

`write` refuses system disks, drives without a serial number (unless `--allow-unserialed`), unclassifiable
images, and images that do not fit. Documentation: [BUILD.md](BUILD.md) · [TESTING.md](TESTING.md) ·
[SECURITY.md](SECURITY.md) · [ARCHITECTURE.md](ARCHITECTURE.md) · [MEDIA-PROFILES.md](MEDIA-PROFILES.md) ·
[ANDROID-USB.md](ANDROID-USB.md) · [TROUBLESHOOTING.md](TROUBLESHOOTING.md) · [CHANGELOG.md](CHANGELOG.md).

## Build Android APK on Windows

This procedure builds the Rust Android native libraries and then compiles the Android APKs from Windows
PowerShell. It uses the Gradle Wrapper committed in this repository; a separate Gradle installation is not
required.

### 1. Required software

| Software | Requirement |
|---|---|
| Windows | Windows 10/11, 64-bit |
| Git for Windows | Git Bash, used to run the Rust native build script |
| JDK | JDK 17 (the Android module compiles Java/Kotlin for JVM 17) |
| Android SDK | Installed; Android SDK Platform 35 and Android build-tools available |
| Android NDK | NDK 28.2.13676358 is the tested developer configuration; the script requires NDK r26 or newer |
| Rust | Stable Rust toolchain with `rustup` and `cargo` |
| WSL | Required by the Windows Gradle `verifyNativeLibs` task; an installed WSL distribution named Ubuntu is used by default |

The Android project declares Android Gradle Plugin 8.7.3 and Gradle 8.9. The Gradle Wrapper downloads the
exact Gradle distribution declared in `android/gradle/wrapper/gradle-wrapper.properties`, including its
configured SHA-256 verification. Do not install a separate Gradle version for this build.

### 2. Open PowerShell and enter the project root

Use the actual directory where you cloned or extracted the repository:

```powershell
cd "G:\My-Workspace\Android\PatronHubDevs-BootForge\PatronHubDevs-BootForge-source-0.9.2"
```

Check the required tools and scripts:

```powershell
java -version
rustc --version
cargo --version
git --version
Test-Path "C:\Program Files\Git\bin\bash.exe"
Test-Path ".\scripts\build-android-native.sh"
Test-Path ".\scripts\verify-native-libs.sh"
```

The two `Test-Path` commands should return `True`. The project path above is an example; change it to
your actual checkout location.

### 3. Configure the Android NDK

Set and verify the NDK path:

```powershell
$ndk = "$env:LOCALAPPDATA\Android\Sdk\ndk\28.2.13676358"
Test-Path $ndk
```

Configure the environment variables for the Windows NDK toolchain:

```powershell
$env:ANDROID_NDK_HOME = $ndk -replace '\\','/'
$env:NDK_HOST_TAG = "windows-x86_64"
```

The NDK path must exist. `NDK_HOST_TAG` selects the Windows 64-bit NDK prebuilt toolchain.

### 4. Build the Rust Android native libraries

From the repository root, run the native build script through Git Bash:

```powershell
& "C:\Program Files\Git\bin\bash.exe" scripts/build-android-native.sh
```

With no ABI arguments, the script attempts to build all three supported Android ABIs:

- `arm64-v8a`
- `armeabi-v7a`
- `x86_64`

The script installs the required Rust Android targets through `rustup`, builds the native library, stages it
under `android/app/src/main/jniLibs/`, and runs the native-library verifier. Do not continue if this step
fails. The script removes previously staged ABI directories before rebuilding, so only the ABIs built in
this run remain available for packaging.

### 5. Check WSL for Gradle native-library verification

On Windows, the Gradle `verifyNativeLibs` task invokes the verifier inside WSL, not Git Bash. The default
distribution is Ubuntu. Check WSL from PowerShell:

```powershell
wsl.exe -l -v
```

If Ubuntu is not installed, install/configure a WSL distribution and ensure the required project files are
accessible from it. If your distribution has a different name, pass it to Gradle, for example:

```powershell
-Pbootforge.wslDistro=Debian
```

Use the actual installed distribution name. The Gradle verifier converts Windows paths with `wslpath`
and runs `scripts/verify-native-libs.sh` inside that distribution.

### 6. Download Gradle and build the APKs

Enter the Android project directory:

```powershell
cd android
Test-Path ".\gradlew.bat"
```

The wrapper file should exist. The first Gradle command downloads Gradle 8.9 automatically if it is not
already cached. Check the version:

```powershell
.\gradlew.bat --version
```

Run the native-library verification task:

```powershell
.\gradlew.bat :app:verifyNativeLibs
```

Build the Debug APK:

```powershell
.\gradlew.bat :app:assembleDebug
```

Build the Release APK:

```powershell
.\gradlew.bat :app:assembleRelease
```

You can run the verification and both build tasks together:

```powershell
.\gradlew.bat :app:verifyNativeLibs :app:assembleDebug :app:assembleRelease
```

**Release signing:** `assembleRelease` requires a valid, maintainer-provided
`android/keystore.properties` and keystore. The required properties are `storeFile`, `storePassword`,
`keyAlias`, and `keyPassword`. Do not commit the keystore or signing properties. Debug builds do not
require this release signing configuration. The project intentionally does not silently sign release builds
with a default or debug key.

### 7. Locate the generated APKs

Because the current working directory is `android/`, the output paths are:

```text
app/build/outputs/apk/debug/app-debug.apk
app/build/outputs/apk/release/app-release.apk
```

Check that the files exist:

```powershell
Test-Path ".\app\build\outputs\apk\debug\app-debug.apk"
Test-Path ".\app\build\outputs\apk\release\app-release.apk"
```

### 8. Install and test the Debug APK

Connect an Android device with USB debugging enabled, then check that ADB detects it:

```powershell
adb devices
```

Install the Debug APK:

```powershell
adb install -r ".\app\build\outputs\apk\debug\app-debug.apk"
```

Launch BootForge and test it on a physical Android device. Compilation and installation alone do not prove
that USB OTG writing or booting works.

### Build verification checklist

- [ ] Rust Android native build completes successfully.
- [ ] Native-library verification passes for every ABI staged for packaging.
- [ ] Debug APK builds successfully.
- [ ] Release APK builds successfully with the intended signing key.
- [ ] APK contains the intended native libraries and ABI set.
- [ ] APK installs and launches on a physical Android device.
- [ ] USB OTG detection works with a physical USB drive.
- [ ] ISO inspection and compatibility classification work.
- [ ] Writing and read-back verification work on supported media.
- [ ] Boot tests are performed on representative hardware.

**Release warning:** A successful compilation is not proof of hardware compatibility, successful booting,
or production readiness. Mark tests that have not actually been performed as `NOT VERIFIED`.

### Troubleshooting

**Gradle Wrapper cannot download Gradle**

Check the internet connection and inspect the wrapper configuration:

```powershell
Get-Content ".\gradle\wrapper\gradle-wrapper.properties"
```

**Java or Gradle compatibility error**

Check the active JDK:

```powershell
java -version
```

Use JDK 17 for this project configuration. Confirm that `JAVA_HOME` and `PATH` point to the intended JDK.

**Android NDK not found**

Check the configured NDK directory:

```powershell
Test-Path "$env:LOCALAPPDATA\Android\Sdk\ndk\28.2.13676358"
```

**Native build fails**

Confirm that Git Bash is installed, `ANDROID_NDK_HOME` points to the NDK directory, and
`NDK_HOST_TAG` is set to `windows-x86_64`. Review the native build output before retrying.

**Gradle native-library verification fails on Windows**

Check that WSL is installed and that the configured distribution is available:

```powershell
wsl.exe -l -v
```

The default distribution name is `Ubuntu`. If yours differs, use
`-Pbootforge.wslDistro=<YourDistroName>` with the Gradle command.

**Gradle build fails**

Run with additional diagnostic output:

```powershell
.\gradlew.bat :app:assembleDebug --stacktrace
.\gradlew.bat :app:assembleRelease --info --stacktrace
```

Do not treat a failed or incomplete build as a successful release.

## Layout

`crates/` Rust engine, adapters, CLI, JNI · `android/` Kotlin/Compose app · `scripts/` build and check scripts ·
top-level `*.md` documentation.

## License

BootForge's own source code is released under the [MIT License](LICENSE) — Copyright (c) 2026 PatronHubDevs IT Services
(SPDX identifier: `MIT`).

* **Third-party software keeps its own licences.** The Rust crates and Android/Kotlin libraries BootForge uses are
  licensed by their authors (MIT, Apache-2.0, Unlicense and similar permissive terms); their notices and licence texts
  are in [THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt) and in the app under **About > Open Source Licenses**.
  BootForge does not change or override any of them.
* **The application as a whole is not declared MIT-licensed.** The name, logo and launcher icon have not been
  checked for provenance and are not covered by this statement. See [LICENSE-NOTICE.md](LICENSE-NOTICE.md) for what has and has not been verified.
* The Android library licences could not be read from their published artifacts when this was written; confirm them with a
  Gradle licence report before distributing a build.
