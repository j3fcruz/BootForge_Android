# Building

## Linux CLI (verified here)
Rust ≥ 1.90 (developed on 1.97). `scripts/build-linux.sh` runs fmt, clippy `-D warnings`, the whole test suite,
builds the release CLI and writes a SHA-256 into `dist/`. `scripts/package-linux.sh` makes the tarball.

## Everything checkable on a Linux host
`scripts/check-all.sh`: fmt, clippy, `cargo test --workspace`, Windows-adapter type-check, JNI test under a JVM,
Kotlin logic tests, Android-stub type-check, and `bash -n` on every script. Needs a JDK and Gradle's bundled Kotlin
jars (`gradle` on PATH). Loop-device tests need root + `losetup`.

## Android APK (**not built here**)
Prerequisites: JDK 17+, Android SDK (platform 35 + build-tools), NDK r26+, Rust with the Android targets, Gradle
8.9+ (see wrapper note).

```sh
export ANDROID_HOME=...  ANDROID_NDK_HOME=...
scripts/build-android.sh [--release] [--abis arm64-v8a,x86_64]     # or build-android.ps1 on Windows
```
The script stops with `BLOCKED: …` (exit 2) if a prerequisite is missing; it never skips a step silently.
Individual steps:

| Step | Command |
|---|---|
| native libraries | `scripts/build-android-native.sh [abi …]` → `android/app/src/main/jniLibs/<abi>/` (16 KiB page alignment flag set) |
| verify native libraries | `scripts/verify-native-libs.sh [--require abi,…]` (ELF machine, all JNI exports present) |
| unit tests | `cd android && ./gradlew :app:testDebugUnitTest` |
| lint | `./gradlew :app:lintDebug` |
| debug APK | `./gradlew :app:assembleDebug` |
| release APK | `./gradlew :app:assembleRelease` |
| APK integrity info | `scripts/apk-info.sh app.apk` → SHA-256, application id, version, timestamp, signer-certificate SHA-256, ABI inventory (`<apk>.info.json`) |

* **ABIs.** Gradle's `abiFilters` are computed from the libraries actually present, and
  `build-android-native.sh` deletes ABI directories it did not just build, so an APK never advertises an ABI it
  does not contain. A release build fails (`verifyNativeLibs`) if no valid native library exists.
* **Signing.** Create `android/keystore.properties` (`storeFile`, `storePassword`, `keyAlias`, `keyPassword`); it is
  git-ignored. A release build without it fails (`verifyReleaseSigning`); `-PallowUnsignedRelease=true` produces an
  explicitly unsigned APK for CI smoke tests. No key is committed and there is no fallback key.
* **Gradle wrapper.** `gradlew`/`gradle-wrapper.jar` are *not* committed. Generate them once with
  `cd android && gradle wrapper --gradle-version 8.9`. (Generating them offline works with `--no-validate-url`;
  the wrapper was never run against the real distribution.)

None of the Android steps above was executed in the authoring environment (no SDK/NDK, Maven/Google hosts and
rustup targets unreachable). `build.gradle.kts` has not been evaluated by Gradle.

## Windows CLI (**not built here**)
`scripts/package-windows.sh` (needs `x86_64-pc-windows-gnu` + MinGW) or natively with MSVC:
`cargo build --release -p bootforge-cli`. Run as Administrator.

## Source archive
`scripts/package-source.sh` excludes `target/`, `dist/`, Gradle/IDE output, native libraries, APKs and signing files.

## Updating from 0.2.0 to 0.3.0
The Rust engine changed (write-protect detection, compatibility levels), so the native libraries from 0.2.0 are stale:
rebuild them before building the app, otherwise the app reports every image as `UNKNOWN` compatibility and refuses to
continue (a safe failure). Windows (Git Bash): see the NDK notes above; then, from the `android` folder:
`.\gradlew.bat testDebugUnitTest assembleDebug`. Device tests: `.\gradlew.bat connectedDebugAndroidTest`.

## Gradle tasks: what needs what (0.3.2)
| You run | Native verification | Release signing check |
|---|---|---|
| `testDebugUnitTest`, `lintDebug` | no (not consumed) | no |
| `assembleDebug`, `bundleDebug` | yes, before `merge<Variant>JniLibFolders` | no |
| `assembleRelease`, `bundleRelease` | yes | yes, before `packageRelease` / `bundleRelease` |
| `verifyNativeLibs` / `verifyReleaseSigning` | each on its own | |

`gradlew test lint assembleDebug` runs the release *test* and *lint* variants too; they no longer require a keystore.
A release artifact requires `android/keystore.properties` with `storeFile`, `storePassword`, `keyAlias`, `keyPassword`
(in a `.properties` file write Windows paths with `/` or `\\`). Missing or incomplete credentials stop the release
build at `verifyReleaseSigning`, naming only the missing keys, never values. `-PallowUnsignedRelease=true` produces an
unsigned (non-installable) release artifact on purpose.

On Windows the native verifier runs inside WSL: `wsl.exe -d Ubuntu --exec bash <script> --require <abis> <dir>`, with
paths converted by `wslpath -u`. Use another distribution with `-Pbootforge.wslDistro=<name>`; the verifier is stopped after
180 s (`-Pbootforge.verifyTimeoutSeconds=`). Non-Windows hosts run `bash` directly.

`android/tools/test-gradle-wiring.sh` tests this wiring with Gradle against *stubbed* Android tasks. It cannot prove
the real AGP task graph. To check that on a machine with the SDK:
`.\gradlew.bat :app:assembleDebug --dry-run`, `.\gradlew.bat test lint assembleDebug --dry-run` (neither may list
`verifyReleaseSigning`) and `.\gradlew.bat :app:assembleRelease --dry-run` (must list both).
