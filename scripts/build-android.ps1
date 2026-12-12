<#
 End-to-end Android build for Windows (PowerShell 5.1+ / 7+).
   .\scripts\build-android.ps1 [-Release] [-Abis arm64-v8a,x86_64] [-SkipNative]
 Stops with "BLOCKED:" and exit code 2 when a prerequisite is missing.
 STATUS: written for Windows but never executed (no PowerShell in the authoring environment).
 The native-library step needs a Windows NDK host tag (windows-x86_64) and bash for
 scripts/build-android-native.sh (Git for Windows or WSL); verification of the .so files uses readelf.
#>
param([switch]$Release, [string[]]$Abis = @(), [switch]$SkipNative)
$ErrorActionPreference = 'Stop'
$Root = Split-Path -Parent $PSScriptRoot
Set-Location $Root
$blocked = @()
foreach ($t in 'cargo', 'java') { if (-not (Get-Command $t -ErrorAction SilentlyContinue)) { $blocked += "$t not found" } }
$sdk = if ($env:ANDROID_HOME) { $env:ANDROID_HOME } else { $env:ANDROID_SDK_ROOT }
if (-not $sdk -or -not (Test-Path $sdk)) { $blocked += 'ANDROID_HOME / ANDROID_SDK_ROOT is not set to an Android SDK' }
if (-not $SkipNative -and (-not $env:ANDROID_NDK_HOME -or -not (Test-Path $env:ANDROID_NDK_HOME))) { $blocked += 'ANDROID_NDK_HOME is not set to an NDK (r26+) directory' }
$bash = Get-Command bash -ErrorAction SilentlyContinue
if (-not $bash) { $blocked += 'bash not found (install Git for Windows or use WSL): the native build script is a bash script' }
$gradle = if (Test-Path "$Root\android\gradlew.bat") { "$Root\android\gradlew.bat" } elseif (Get-Command gradle -ErrorAction SilentlyContinue) { 'gradle' } else { $null }
if (-not $gradle) { $blocked += "no Gradle: run 'gradle wrapper --gradle-version 8.9' in android\ or install Gradle 8.9+" }
if ($blocked.Count -gt 0) { $blocked | ForEach-Object { Write-Error "BLOCKED: $_" -ErrorAction Continue }; exit 2 }

function Step($name, [scriptblock]$body) { Write-Host "== $name"; & $body; if ($LASTEXITCODE -ne 0) { throw "$name failed ($LASTEXITCODE)" } }
Step 'rust tests' { cargo test --workspace --locked }
if (-not $SkipNative) { Step 'native libraries' { bash scripts/build-android-native.sh @Abis } }
Step 'verify native libraries' { bash scripts/verify-native-libs.sh }
Push-Location android
try {
  Step 'unit tests' { & $gradle --no-daemon :app:testDebugUnitTest }
  Step 'lint' { & $gradle --no-daemon :app:lintDebug }
  Step 'debug APK' { & $gradle --no-daemon :app:assembleDebug }
  if ($Release) { Step 'release APK' { & $gradle --no-daemon :app:assembleRelease } }
} finally { Pop-Location }
$out = Join-Path $Root 'dist\android'; New-Item -ItemType Directory -Force $out | Out-Null
Get-ChildItem android\app\build\outputs\apk -Recurse -Filter *.apk | ForEach-Object {
  Copy-Item $_.FullName $out
  $h = (Get-FileHash $_.FullName -Algorithm SHA256).Hash.ToLower()
  Write-Host "$($_.Name)  sha256=$h"
}
Write-Host "Run scripts/apk-info.sh (bash) on each APK for signer-certificate and ABI inventory."
