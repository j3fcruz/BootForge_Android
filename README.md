# PatronHubDevs BootForge

**CREATE. WRITE. VERIFY. BOOT.** — publisher: PatronHubDevs IT Services · https://patronhubdevs.com

A bootable-USB creation engine with one authoritative Rust core, a Linux/Windows CLI, and an Android app
(`com.patronhubdevs.bootforge`) that talks to USB mass-storage drives directly over USB OTG, without root.
It is an independent, Rufus-*inspired* workflow (pick image → pick drive → analyse → confirm → write →
verify); it contains no Rufus code, text or branding.

> **Status: development release 0.9.2 (build 21).** Not production-ready. The engine is tested with 221 automated Rust tests
> and 179 Kotlin tests against software models, and the app has been run on an Android phone. A drive written by BootForge has
> booted on one ASUS laptop for Linux Mint 22.3 and for Tails 7.19 (UEFI). Everything else, including other drives, other
> computers and the newest screens' behaviour with real hardware, is **NOT VERIFIED**. No telemetry, ads, accounts, cloud or AI of any kind.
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
computer boots the drive: boot has been confirmed only on the one laptop and the two images named above. Reports say `UNVERIFIED` when verification is off.

## What it deliberately does not do

NTFS / UEFI:NTFS media · legacy-BIOS boot code for extracted media · WIM splitting · USB Attached SCSI (UAS) ·
ESD handling · Secure Boot claims · desktop GUI (a CLI is provided) · resume of interrupted writes (never automatic).

## Verified vs. unverified (honest summary)

| Area | State |
|---|---|
| Rust engine: safety, image reading (ISO9660/Joliet/UDF), GPT + FAT32 writers, verification, raw + extract orchestration | implemented; **221 Rust tests pass**, FAT32/GPT also cross-checked with libblkid and pyfatfs |
| USB Bulk-Only + SCSI | implemented; tested against a software BOT target only |
| JNI bridge | tested under a real JVM with a Java-side BOT target (fd ownership, cancel, invalid input) |
| Android app | Kotlin logic unit-tested on a JVM (179 tests). The APK is built and run on a phone by the maintainer (see below); the Compose UI is not covered by automated UI tests |
| Windows adapter | type-checked only; never built or run on Windows |
| Physical USB drives, boot tests | Linux Mint 22.3 and Tails 7.19 booted in UEFI on one ASUS laptop; **no other hardware tested** |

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

## Build the Android app on Windows

This is the build path the maintainer uses on Windows 10/11 (64-bit). The Rust engine is compiled for Android first, then Gradle
packages it. A Gradle install is not needed: the project's **Gradle Wrapper** (`gradlew.bat`) downloads the Gradle version the
project declares the first time it runs.

### 1. Install the tools

| Software | Requirement |
|---|---|
| Git for Windows | Provides Git Bash, which runs the native build script |
| JDK | 17 or newer (the Android Gradle Plugin 8.7.3 needs 17+) |
| Android SDK | Platform 35 and build-tools, installed with Android Studio or the command-line tools; set `ANDROID_HOME` or `sdk.dir` in `android\local.properties` |
| Android NDK | 28.2.13676358 (r26 or newer works with the script) |
| Rust | Stable toolchain via [rustup](https://rustup.rs). On Windows it asks for the Visual Studio C++ Build Tools; install them when prompted |

Do not install a separate Gradle unless you want to develop the build itself.

### 2. Get the source

```powershell
git clone https://github.com/j3fcruz/BootForge_Android.git
cd BootForge_Android
```

Check the tools (each command must print a version, and the two paths must print `True`):

```powershell
java -version
rustc --version
cargo --version
git --version
Test-Path "C:\Program Files\Git\bin\bash.exe"
Test-Path ".\scripts\build-android-native.sh"
```

### 3. Point the build at the NDK

```powershell
$ndk = "$env:LOCALAPPDATA\Android\Sdk\ndk\28.2.13676358"
Test-Path $ndk                                 # must print True
$env:ANDROID_NDK_HOME = $ndk -replace '\\','/'
$env:NDK_HOST_TAG = "windows-x86_64"
```

### 4. Build the Rust native libraries

Run from the project root. This installs the Android Rust targets, builds `libbootforge_ffi.so` for `arm64-v8a`,
`armeabi-v7a` and `x86_64`, and checks them. Do not continue if it fails.

```powershell
& "C:\Program Files\Git\bin\bash.exe" scripts/build-android-native.sh
```

The libraries are written to `android/app/src/main/jniLibs/`. They are never committed, so rebuild them after every Rust change.

### 5. Download Gradle and build

```powershell
cd android
.\gradlew.bat --version
```

The first run downloads the Gradle distribution named in `android\gradle\wrapper\gradle-wrapper.properties` (internet required)
and caches it. Then:

```powershell
.\gradlew.bat :app:verifyNativeLibs :app:assembleDebug
```

The debug APK is `android\app\build\outputs\apk\debug\app-debug.apk`. It needs no signing key.

If `gradlew.bat` or `gradle\wrapper\` is missing (for example in a source archive that omits them), create the wrapper once with a
locally installed Gradle 8.9 or newer: `gradle wrapper --gradle-version 8.9` inside `android\`, then use `gradlew.bat` as above.

### 6. Build a signed release APK

A release build is deliberately **refused** without signing details: there is no debug-key fallback. Create your own keystore once
(keep it and its passwords safe and private; if you lose it you can never ship an update under the same signature):

```powershell
keytool -genkeypair -v -keystore C:\Users\you\Signing\bootforge-release.jks -alias bootforge -keyalg RSA -keysize 4096 -validity 10000
```

Then create `android\keystore.properties` (this file and the keystore are ignored by Git; never commit or share them):

```properties
storeFile=C:/Users/you/Signing/bootforge-release.jks
storePassword=YOUR_STORE_PASSWORD
keyAlias=bootforge
keyPassword=YOUR_KEY_PASSWORD
```

Build, then confirm the APK is signed with your key:

```powershell
.\gradlew.bat :app:verifyNativeLibs :app:assembleDebug :app:assembleRelease
& "$env:LOCALAPPDATA\Android\Sdk\build-tools\<version>\apksigner.bat" verify --print-certs ".\app\build\outputs\apk\release\app-release.apk"
```

The release APK is `android\app\build\outputs\apk\release\app-release.apk`. If signing details are missing or wrong, Gradle stops at
`verifyReleaseSigning` and says exactly what is missing.

### 7. Install and test on a phone

With USB debugging enabled on the phone:

```powershell
adb devices
adb install -r ".\app\build\outputs\apk\debug\app-debug.apk"
```

Test on a real phone with a real USB drive before distributing anything. A successful build is **not** proof of hardware
compatibility, booting or readiness; report anything you did not test as `NOT VERIFIED`.

Before distributing a build, confirm each of these:

- [ ] Native libraries build and `verifyNativeLibs` passes
- [ ] Debug and release APKs build, and the release APK's signing certificate is yours
- [ ] The APK contains the native libraries for each ABI you support
- [ ] It installs and launches on a physical Android device
- [ ] USB OTG detection works with a physical drive
- [ ] ISO inspection and classification work
- [ ] Writing and read-back verification work on supported media
- [ ] Booting is tested on representative hardware

### Troubleshooting

| Problem | What to check |
|---|---|
| Gradle cannot download | Internet or proxy settings; `Get-Content .\gradle\wrapper\gradle-wrapper.properties` |
| Java or Gradle version error | `java -version` must be 17 or newer; use the JDK the Android Gradle Plugin supports |
| `SDK location not found` | Set `ANDROID_HOME`, or add `sdk.dir=C\:\\Users\\you\\AppData\\Local\\Android\\Sdk` to `android\local.properties` |
| NDK not found | `Test-Path "$env:LOCALAPPDATA\Android\Sdk\ndk\28.2.13676358"`, then redo step 3 |
| Native build fails | NDK variables set in the same PowerShell window, Git Bash installed, Visual Studio C++ Build Tools installed; read the script output before retrying |
| Release build stops at `verifyReleaseSigning` | `android\keystore.properties` is missing, incomplete, or `storeFile` does not exist |
| Any Gradle failure | Re-run with `--stacktrace` (or `--info --stacktrace`) and read the first error |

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
