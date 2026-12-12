# BootForge 0.3.2 (build 5) — Gradle build repair report

## Diagnosis (before editing)
* **Root cause:** `verifyReleaseSigning` (and `verifyNativeLibs`) were attached to `preReleaseBuild`. AGP runs
  `preReleaseBuild` for *every* release-variant task, including `lintRelease` and `testReleaseUnitTest`. `gradlew test lint
  assembleDebug` runs those (the `test` and `lint` lifecycle tasks cover all variants), so a debug command demanded a keystore.
* **Affected file:** `android/app/build.gradle.kts` only.
* **Wrong relationship:** release-credential validation depended on a *variant pre-build* task instead of the task that
  produces a release artifact.
* **Correction:** per-variant wiring with `androidComponents.onVariants`: native verification before
  `merge<Variant>JniLibFolders` (the task that consumes the staged libraries, so debug and release both); signing validation
  before `package<Release>` and `bundle<Release>` only.
* **Regression risks:** (1) task names are AGP conventions; if AGP renames them the wiring would silently not attach
  (lazy `matching` is tolerant by design); (2) debug APKs now require native libraries (as the acceptance table demands).

## VERIFIED (executed here, results inspected)
* `android/tools/test-gradle-wiring.sh`: **29 passed, 0 failed**, Gradle 8.14.3 on Linux, with the real `build-support`
  blocks extracted from `build.gradle.kts` and **stubbed** AGP tasks:
  debug unit test / debug lint / `test lint assembleDebug` need no signing; `assembleDebug`/`bundleDebug` run native
  verification and not signing; `assembleRelease`/`bundleRelease` run both, each exactly once; `lintRelease` and
  `testReleaseUnitTest` do not run signing; the previous wiring reproduces the reported failure on the same stub graph.
* Real task actions: signing validation fails for a missing file, a missing key (names `keyAlias`), a missing keystore
  file, passes for complete credentials, passes with `-PallowUnsignedRelease=true` (with a warning); no password text ever
  appeared in output. Native verification passes for a valid ELF, rejects an empty library and the no-library case, and
  runs the real `scripts/verify-native-libs.sh`.
* WSL path: with a recording `wsl.exe` stand-in on PATH the invocation is exactly
  `wsl.exe -d Ubuntu --exec wslpath -u <path>` and `wsl.exe -d Ubuntu --exec bash <script> --require <abis> <dir>`; a
  `wslpath` failure gives the clear error; a hung verifier is killed after the timeout.
* Configuration cache: entry stored and reused in the stub project.
* `scripts/check-all.sh`: all host checks pass (145 Rust tests, 21 JNI checks, 53 Kotlin tests, wiring test).
* `scripts/verify-native-libs.sh` audit by reading: checks every directory and every `--require`d ABI; rejects missing,
  empty/non-ELF, wrong-CPU libraries and missing JNI exports; exits non-zero on any failure; prints SHA-256 and size.

## IMPLEMENTED
* `build.gradle.kts`: typed tasks `VerifyNativeLibs` and `ValidateReleaseSigning` (declared inputs, no script-object
  capture); credentials read through a tracked provider; release `signingConfig` created only when all four values exist;
  validation checks file, four names and keystore existence; errors never include values; WSL invocation kept verbatim
  with timeout and configurable distro (`-Pbootforge.wslDistro`); non-Windows hosts run `bash` directly.
* `android/tools/test-gradle-wiring.sh` (new), `scripts/check-all.sh` (runs it), `BUILD.md`, `CHANGELOG.md`, version 0.3.2.

## NOT VERIFIED
* **The real AGP 8.7.3 task graph.** No Android Gradle Plugin could be resolved here, so `:app:tasks --all`, `--dry-run`
  of real tasks, `lintDebug`, `testDebugUnitTest`, `assembleDebug`, the APK, and `validateSigningRelease` were **not run**.
  The stub graph assumes AGP's documented task names and that `lintRelease`/`testReleaseUnitTest` do not depend on
  `packageRelease`.
* The WSL branch against a real `wsl.exe` and Ubuntu (only a stand-in was used). Windows PowerShell commands were not run.
* Whether the real `.so` files in your tree pass on your machine (your hashes were not available to re-check).
* Whole-file Kotlin DSL compilation: the extracted blocks compiled and ran in Gradle; the `android { }` block and
  `androidComponents` accessor use were only parse-checked.
* `git status/diff`: this workspace is not a git repository.

## BLOCKED
* Release APK/AAB: no signing credentials exist here (and none were invented). Classified as blocked, not as a debug defect.
* Real-AGP validation: needs your machine (Maven/Google hosts unreachable from the authoring sandbox).

## FILES MODIFIED
`android/app/build.gradle.kts`, `android/app/src/main/kotlin/com/patronhubdevs/bootforge/Changelog.kt`,
`android/tools/test-gradle-wiring.sh` (new), `scripts/check-all.sh`, `Cargo.toml`, `Cargo.lock`, `BUILD.md`, `CHANGELOG.md`,
`BUILD-REPAIR-REPORT.md` (new).

## BUILD STATUS
* Debug build: **NOT VERIFIED** (needs your Gradle run). Native verification: **PASSED** in the stub harness only.
* Release signing validation: **PASSED** (task logic, stub harness). Release APK/AAB: **BLOCKED**.

## REMAINING RISKS
* AGP task-name convention (`merge<V>JniLibFolders`, `package<V>`, `bundle<V>`) not checked against the real graph.
* Hashes are reported, not compared: no authoritative expected hash exists (rebuilt libraries differ), so freshness of a
  staged library vs. the Rust sources is not enforced.
* `keystore.properties` backslashes in Windows paths must be escaped (the error message says so).

## Run on your machine (PowerShell 5.1)
```
cd <project>\android
.\gradlew.bat --stop
.\gradlew.bat :app:verifyNativeLibs
.\gradlew.bat test lint assembleDebug --dry-run     # must NOT list verifyReleaseSigning
.\gradlew.bat clean test lint assembleDebug
.\gradlew.bat :app:assembleRelease --dry-run        # must list verifyNativeLibs and verifyReleaseSigning
```
