# Releasing (standing rules)

Every delivery that changes the app gets a new version. Never re-use a version for different content.

1. Bump `versionName` and `versionCode` in `android/app/build.gradle.kts` (versionCode +1) and `version` in `Cargo.toml`.
2. Add a `ReleaseNotes` entry for that exact `versionName` at the top of `Changelog.kt` (what's new in the About screen),
   and a section in `CHANGELOG.md`. Describe only what that release contains.
3. Run `scripts/check-all.sh`.
4. Package: `scripts/package-android.sh [android_dir]` → `dist/BootForge-android-project-<versionName>-build<versionCode>.zip`
   (+ `.sha256`). It refuses to run if the changelog has no entry for the version. `scripts/package-source.sh` names the source
   archive with the version.
5. Update `DELIVERY-REPORT.md` and report only what actually ran.
