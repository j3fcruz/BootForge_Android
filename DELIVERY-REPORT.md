# BootForge 0.3.6 (build 9) — Compile fix for the 0.3.5 build script

## What happened
0.3.5 did not build on your machine: `gradlew clean` failed at configuration with `build.gradle.kts:101:27: Unresolved reference: io` (`java.io.ByteArrayOutputStream()`). The 0.3.5 process-lifecycle logic was never reached. This was my error.

## Root cause
In the real build the plugins add a project extension called `java`. In a Kotlin DSL script it takes precedence over the `java` package, so every fully-qualified `java.io.*` name fails. My test stub had no such extension, so the 0.3.5 tests passed while the real script could not compile. I told you 0.3.5 passed 41/41; that was true of the stub, and the stub was blind to this error.

## Implemented
* `ByteArrayOutputStream` and `IOException` are imported and used by simple name; no `java.*` qualified name remains in the script body.
* `var timedOut = false` (compiler warning "initializer is redundant") is now a `val` computed by the `try` expression. No behaviour change.
* Test gap closed: the stub project now declares a top-level `java` value, so the same shadowing happens in the harness.
* Process lifecycle logic, signing task, wiring, WSL invocation, ABIs, app and Rust code: unchanged from 0.3.5.

## PASSED (executed here)
* Canary: a script containing `java.io.File(...)` fails in the shadowed stub with the identical "Unresolved reference: io" (so the harness now catches this class of error).
* Wiring and lifecycle harness 41/41; `scripts/check-all.sh` ALL HOST CHECKS PASSED.

## NOT VERIFIED
* That the script compiles under your real Kotlin DSL and Android plugin. It is the same shadowing mechanism, but I cannot run the real plugin here. I checked other shadow risks by search: the only qualified `java.*`/`kotlin.*` names left are imports.
* On Windows/WSL: that the watchdog exception is gone and that stopping `wsl.exe` ends the bash inside WSL (see the 0.3.5 report).
* Everything about APKs, installing, USB writing, booting.

## BLOCKED
Release signing and any release APK: no keystore; `verifyReleaseSigning` unchanged and enforced.

## Please run on Windows
`.\gradlew.bat --stop`, `clean`, `:app:verifyNativeLibs`, `:app:assembleDebug`, `:app:assembleRelease` (expected to stop at `verifyReleaseSigning`). Send the log; look for no `Exception in thread` and no `w:` warnings from the script.

---

# BootForge 0.3.5 (build 8) — Native verification process lifecycle repair

Scope: `verifyNativeLibs` in `android/app/build.gradle.kts` only (plus tests, changelog, version). No app feature changed.

## Root cause (confirmed against your log and the code)
* Your trace points at `build.gradle.kts:147`, which in 0.3.4 is the watchdog's `process.waitFor(timeout, SECONDS)`; line 151 of the same task called `watchdog.interrupt()` after every normal exit.
* If the watchdog had not yet returned from its own `waitFor`, the interrupt landed there; nothing caught it, so it printed as an uncaught thread exception. Gradle still succeeded because the main thread had already finished.
* Also found: on timeout the child was never waited for and grandchildren were not killed; interruption of the task thread was not handled; the WSL path conversion had no timeout; exit code 0 with no `OK` lines would have passed.

## Implemented
* Watchdog thread removed. `NativeProcess.run`: timed `waitFor` on the task thread; one reader thread drains stdout+stderr (first 1 MiB kept, rest discarded, so no pipe deadlock).
* Timeout / interrupt / error: `destroy()` on the process and all descendants, 5 s grace, `destroyForcibly()`, second wait. Interrupt flag restored, failure propagated as a GradleException. Start failure gives a diagnostic (WSL: points to `wsl.exe -l -v`).
* Success now also requires an `OK <abi>:` line for every required ABI.
* Not changed (diffed against 0.3.4): ABI list, `wsl.exe -d Ubuntu --exec wslpath -u` and `--exec bash` invocation, native paths, `ValidateReleaseSigning`, the `androidComponents` wiring, debug/release separation, verifier script, Rust code, app code. Timeout default still 180 s (`-Pbootforge.verifyTimeoutSeconds`).

## PASSED (executed here, Linux sandbox, stub Android plugin, real task code; 41 of 41, run 3 times)
Normal completion without an exception (7 runs); nonzero exit with both streams kept; 20 MB output without deadlock; timeout kills the child and its grandchild (~2 s); interrupt terminates the child, restores the interrupt flag and propagates; child cannot start; WSL unavailable; exit 0 with malformed output rejected; all earlier signing/graph/WSL tests unchanged. `scripts/check-all.sh`: ALL HOST CHECKS PASSED.

## NOT VERIFIED
* The old exception did NOT reproduce in this sandbox (the race is timing- and OS-dependent; your Windows JVM showed it), so I cannot show the new tests failing on the old code. The cause rests on the trace line numbers plus code reading.
* On real Windows/WSL: that the exception is gone, and that stopping `wsl.exe` also ends the bash process inside WSL (Windows cannot see WSL's process tree). Check with `wsl.exe -d Ubuntu --exec ps -ef | grep verify-native` after a timeout.
* Everything about the real Android Gradle Plugin task graph, APKs, installing, USB writing, booting.

## BLOCKED
* Release signing and any release APK: still no keystore. `verifyReleaseSigning` is untouched and still enforced.

## Please run on Windows
`.\gradlew.bat --stop`, `.\gradlew.bat :app:verifyNativeLibs`, `.\gradlew.bat :app:assembleDebug`, `.\gradlew.bat :app:assembleRelease` (expected to stop at `verifyReleaseSigning` without a keystore). Look for: no `Exception in thread`, the same three SHA-256 values (a38e174f…, 068a5b4b…, e6f24b3b…). The hashes are reported, not compared; they match only if the libraries were not rebuilt.

## Remaining risks
Descendant cleanup across the Windows/WSL boundary (above); the 1 MiB output cap (the verifier prints a few lines); `Process.descendants()` needs JDK 9+, which AGP 8.7 already requires (17).

---

# BootForge 0.3.4 (build 7) — Release signing configuration and final build audit

Scope: build tooling only. No application feature changed.

## Debug validation (from the developer's own Windows run of 0.3.3; not repeated)
* PASSED: `--stop`, `clean`, `testDebugUnitTest`, `lintDebug`, `assembleDebug`.
* PASSED: `verifyNativeLibs` through WSL for arm64-v8a, armeabi-v7a, x86_64 (sizes and SHA-256 in the 0.3.3 record).
* NOT VERIFIED (not in the log): debug APK path/size/SHA-256, unit-test count, lint warning count, installation, USB write, boot.

## Release signing audit
* VERIFIED by reading `app/build.gradle.kts`: credentials come only from `android/keystore.properties`; release has no
  debug-key fallback; `verifyReleaseSigning` is wired to `package<Release>` / `bundle<Release>` only; passwords are never printed.
* VERIFIED (developer's run): `assembleRelease` without `keystore.properties` stops at `:app:verifyReleaseSigning` with the intended message.
* VERIFIED: `.gitignore` excludes `keystore.properties`, `*.jks`, `*.keystore`, `*.p12`, `local.properties`, `*.apk`, `*.aab`;
  `package-android.sh` excludes the same from the zip.
* IMPLEMENTED (0.3.4): an empty (0 byte) keystore file is rejected; `storeFile` / `keyAlias` values are trimmed;
  `android/.gitignore` added. PASSED: wiring test 32/32 on a stub Android plugin (relative, sub-folder, absolute path, empty/missing file).
* NOT CHANGED, by design: `verifyReleaseSigning` stays enforced; no fake credentials, no generated keystore, no debug signing.
* NOT VERIFIED: that the real Android Gradle Plugin accepts a real keystore (needs your credentials).
* BLOCKED: release signing, `assembleRelease`, any release APK, certificate inspection. No official keystore was supplied.
  No release APK exists, so there is no path or certificate to report.

## "Unable to strip the following libraries" (`libandroidx.graphics.path.so`, `libbootforge_ffi.so`)
* VERIFIED: the Rust profile sets `strip = true`; a host build of the library reports "stripped", no symbol table, and still exports its JNI symbols.
* VERIFIED: the same warning names a third-party library, so it is not specific to BootForge code.
* Documented by Google: AGP 8.7 defaults to NDK 27.0.12077973. The developer has NDK 25.2.9519653 and 28.2.13676358 only.
* NOT VERIFIED: that the missing default NDK is the cause here. It is the common cause reported elsewhere; confirm with `gradlew :app:assembleRelease --info` on your machine.
* Result: the warning is harmless at run time (libraries are packaged unchanged; R8 keep rules for JNI are intact). No stripping or JNI packaging setting was changed.

## Files
* `BootForge-android-project-0.3.4-build7.zip` (your Gradle wrapper kept; no native libs, keystores or APKs). `PatronHubDevs-BootForge-source-0.3.4.tar.gz`.
* Host checks: `scripts/check-all.sh` ALL HOST CHECKS PASSED (Rust tests, fmt, clippy, JNI checks, Kotlin unit tests, wiring test).

---

# PatronHubDevs BootForge 0.3.3 (build 6) — delivery report

**New evidence (developer's Windows run of 0.3.2):** `clean` and `testDebugUnitTest` succeeded and `lintDebug` ran without any release-signing task, which confirms the build repair and shows the Compose code compiles. `lintDebug` reported one error (`ForegroundServicePermission`), fixed in 0.3.3. Not yet shown: `lintDebug` passing, `assembleDebug`, the APK.

0.3.3 changes only the manifest lint suppression and version.

## (0.3.2 report follows)

0.3.2 is a build-system repair only (see BUILD-REPAIR-REPORT.md); app behaviour is that of 0.3.1.

## (0.3.1 report follows)

Version 0.3.1 = 0.3.0 + the official About, new icon, Settings/Help screens and versioned packaging described below.

**Changes since 0.3.0.** (1) Settings → About implemented to the PatronHubDevs Official Android About Signature 1.1
(IMPLEMENTED; model and changelog mapping **PASSED** in 12 JVM tests; the Compose screen, icon rendering, link opening,
offline behaviour and light/dark rendering are **NOT VERIFIED** — they need the Android build and a device).
(2) New adaptive launcher icon from the supplied artwork (resources only; **NOT VERIFIED** on a device).
(3) **Correction:** the first 0.3.0 delivery's `ui/Screens.kt` contained one stray closing brace after
`DiagnosticsScreen`, a syntax error that would have failed the Android compile. It was found by a parse-level check of
the UI file and removed. That check proves syntax only, not that the Compose code compiles.
(4) Not done, by decision: **light theme.** The app's existing identity is a dark navy theme and every screen uses fixed
dark palette colours; a light theme means reworking all screens, which the standard says not to do as part of this change
(**DEFERRED**). (5) **No product website is shown:** none has been assigned to BootForge and the standard forbids
inventing one; set `PRODUCT_WEBSITE_URL` in `About.kt` when one exists.

Labels: **VERIFIED** (checked by a test or tool that ran in the authoring environment), **IMPLEMENTED** (code exists and is
covered only by the checks named), **PASSED** (an automated test ran and passed), **NOT VERIFIED** (no evidence either way),
**BLOCKED** (could not be done here, reason given), **DEFERRED** (not attempted).

## A. Product status
* The engine, the Android sources and the Kotlin logic are implemented and **PASSED** their host-side tests (section G).
* **No APK was built by the author** (no Android SDK/NDK/Gradle-with-AGP in the authoring environment: **BLOCKED**).
  The developer reports that 0.2.0 built, installed and started on their machine; that is their observation, not evidence
  available here. 0.3.0 has **not** been compiled with the Android toolchain: the Compose screens and the ViewModel
  change are **NOT VERIFIED** until the developer builds them.
* **No physical USB drive was written and nothing was booted.** Every hardware and boot result is **NOT VERIFIED**.
* The product must not be described as "working on hardware" until section J has real entries.

## B. Architecture
Kotlin owns Android integration (USB host, SAF, permissions, foreground service, UI, persisted operation record). Rust
owns media work (image inspection, compatibility, partition/FAT32 writing, BOT/SCSI, verification) behind six JNI
functions. The boundary is JSON in, JSON out; the image is passed as an owned file descriptor, the drive as a transport
callback object. Details: ARCHITECTURE.md. Unchanged in 0.3.0 except additions to the JSON (`compatibility`,
`write_protected`).

## C. Functional improvements in this pass
Findings from inspecting the repository (the developer's `android.zip` equals the 0.2.0 Android source plus the
`org.json` test dependency and a generated Gradle wrapper):

| Gap found | Change | Status |
|---|---|---|
| Write protection discovered only by a failed first write | MODE SENSE(6) at open; tri-state result (true/false/unknown); refused at probe and again before any write | IMPLEMENTED, **PASSED** (mock BOT, JNI) |
| No explicit compatibility outcome | `SUPPORTED`, `SUPPORTED_WITH_LIMITATIONS`, `UNSUPPORTED`, `UNKNOWN`, `INVALID_IMAGE` with explanation, from inspection only; UI gates "Continue" on the first two | IMPLEMENTED, **PASSED** (Rust + parsing); UI **NOT VERIFIED** |
| `progress()` unsynchronised: a late callback could rewrite FAILED as RUNNING | synchronised, ignored unless RUNNING | IMPLEMENTED, **PASSED** |
| Writing screen lacked elapsed time, rate, ETA, connection state | per-phase measured rate; ETA only after 5 s and 8 MiB; connection indicator | IMPLEMENTED; logic **PASSED**, screen **NOT VERIFIED** |
| One generic "Completed" screen | six outcomes plus cancelled; only a verified write is green; what failed / known / drive state / next step | IMPLEMENTED; logic **PASSED**, screen **NOT VERIFIED** |
| No shareable diagnostics | bounded report, serial and image name redacted, user-initiated share | IMPLEMENTED; builder **PASSED**, share intent **NOT VERIFIED** |
| About lacked build number, limits, troubleshooting, safety, notes | added | IMPLEMENTED, **NOT VERIFIED** (UI) |
| Local JVM tests broke on `org.json` | developer's `org.json:json:20240303` adopted | IMPLEMENTED |

Already present from 0.2.0 and re-checked by reading, not changed: BOT only (UAS rejected); CBW/CSW tag and residue
validation; stall clearing and reset recovery; sense handling with bounded retries; revalidation of the device
fingerprint before and after taking the single-operation lock; persist-before-write with refusal if persistence fails;
no auto-resume; sticky native cancel; streaming writes with a bounded buffer; read-back verification from the drive.

## D. Security and data safety
* Image access only through SAF (`OpenDocument`); no storage permissions requested. No network, telemetry, accounts.
* Destructive operation requires: eligible drive (serial present, not write-protected), a typed phrase bound to the
  drive identity, a confirmation token bound to image size, method, capacity and block size, and a matching
  fingerprint at write time. Methods are chosen by the engine, only confirmed by callers.
* JNI: inputs are validated in Rust (JSON parsed with errors returned, descriptor owned from the first instruction,
  panics/exceptions contained); this is covered by the 21 JNI checks.
* Logs and the shared report exclude the drive serial and image name (**PASSED**); engine log lines are bounded.
* Known remaining risk: the report builder redacts exact serial/image-name strings only; other free text in engine
  messages is passed through after control-character stripping and truncation.

## E. USB compatibility
* Supported: Mass Storage class, SCSI transparent command set, Bulk-Only Transport. **UAS is not supported and never
  claimed.** Reported capacity is shown as *reported*; usable space is only established by writing and verifying.
* Behaviour on stalls, short transfers, phase errors, bad CSW tags, timeouts, disconnects, CHECK CONDITION retries and
  write protection: **PASSED** against the mock BOT target (20 integration tests) and a Java-side target through JNI.
* Real drives: **NOT VERIFIED**. A drive that never answers MODE SENSE(6) may delay opening by the BOT timeout
  (not field-tested).

## F. Image compatibility
See COMPATIBILITY.md and MEDIA-PROFILES.md. Hybrid ISO/disk image → raw write (SUPPORTED). Windows UEFI install ISO
(every file < 4 GiB) and allow-listed Debian-family ISO → GPT + FAT32 extraction (SUPPORTED_WITH_LIMITATIONS: UEFI only,
boot untested). Windows images with `install.wim` ≥ 4 GiB → UNSUPPORTED (**BLOCKED**: wimlib not obtainable here).
NTFS/UEFI:NTFS, legacy-BIOS extracted media, ESD → not implemented. No generic Windows UEFI support is advertised.

## G. Testing (authoring environment: Linux x86_64, Rust 1.97, JDK 21, no Android SDK, no USB hardware, no QEMU)
Command: `scripts/check-all.sh` → "ALL HOST CHECKS PASSED".

| Suite | Count | Result |
|---|---|---|
| Rust (`cargo test --workspace --locked`) | 145 | **PASSED**, 0 failures |
| `cargo fmt --check`, `clippy -D warnings` (incl. all targets) | n/a | **PASSED** |
| JNI test against the real cdylib, from a JVM | 21 checks | **PASSED** |
| Kotlin logic (JUnit on a plain JVM) | 53 | **PASSED** |
| Android-specific Kotlin type-check against hand-written stubs | n/a | **PASSED** (stubs only; not the real SDK) |
| Windows adapter type-check | n/a | **PASSED** (type-check only; never run on Windows) |
| Instrumentation tests (`androidTest`) | 9 tests in 3 classes | written, **NOT VERIFIED** (not run) |
| Compose screens, ViewModel, service, manifest | — | **NOT VERIFIED** (never compiled here) |
| Permissions, recreation, background, process death on a device, USB attach/detach, SAF | — | **NOT VERIFIED** |

Coverage of the spec's unit-test list: image parsing, classification, block math/overflow/boundaries/partial blocks,
JSON, state transitions, cancel, recovery, verification and error propagation each have tests in the Rust and Kotlin
suites above; the instrumentation items are in the table's last rows.

## H. Build
* Variant / APK / size / SHA-256 / ABI inventory of an APK: **none obtained**. No APK exists in this delivery.
* `versionName` 0.3.0, `versionCode` 3 (from the sources; not read from a built APK).
* Native libraries: **must be rebuilt** (the Rust changed; the delivered Android project deliberately contains no
  `libbootforge_ffi.so`, because the one in the developer's zip was built from 0.2.0). Use `scripts/build-android-native.sh`
  per BUILD.md; `scripts/verify-native-libs.sh` checks ELF machine and the six JNI exports; the Gradle
  `verifyNativeLibs` task fails the release build without them.
* After the developer builds: `scripts/apk-info.sh <apk>` records SHA-256, size, appId, version, signer and ABIs.
* Linux CLI built here (release, x86_64): see the `.sha256` next to the tarball.

## I. Known limitations
UAS unsupported; BOT only. No WIM splitting, NTFS, legacy BIOS for extracted media, ESD. FAT32 volume capped at 256 GiB.
Verification compares the drive's content with the source; it does not prove a computer will boot it. Compatibility
levels describe structure, not boot success. A drive without a serial number is refused. Progress counts bytes written
by the engine; the bar can be full while the drive flushes (the label says "Flushing"). ETA and rate are measured over the
current phase and omitted when data is insufficient.

## J. Physical hardware validation
**Software:** as section G.
**Physical write tests:** none performed — **NOT VERIFIED**.
**Boot tests:** none performed — **NOT VERIFIED**.
Procedure and a boot-validation record template: HARDWARE-TEST-MATRIX.md, sections F and G. No row is marked PASS.

## K. Next critical work
1. Rebuild the native libraries from this tree, build the debug APK, and fix any Compose compile errors in the changed
   screens (the only code this pass could not compile).
2. Run `connectedDebugAndroidTest` on a device; then execute HARDWARE-TEST-MATRIX.md rows A1–A8 with real drives.
3. Boot-test the three media types on real UEFI hardware and record results in section G of the matrix.
4. Decide on Windows `install.wim` ≥ 4 GiB (wimlib or NTFS/UEFI:NTFS) — it is the largest functional gap for Windows media.
5. Measure write/verify throughput on real drives before tuning buffer or transfer sizes.
