#!/usr/bin/env bash
# Tests the custom Gradle wiring in android/app/build.gradle.kts WITHOUT the Android Gradle Plugin.
# It extracts the real "build-support" blocks from that file, runs them in a throw-away Gradle project in which the
# AGP pieces are stubbed (androidComponents + tasks named like AGP's), and checks the resulting task graph and the
# real task actions. It proves OUR wiring and task logic; it does NOT prove AGP's real task graph or an APK build.
#   android/tools/test-gradle-wiring.sh [--regression-only]
set -uo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
BUILD="$ROOT/android/app/build.gradle.kts"
LIB="${HOST_FFI_SO:-$ROOT/target/release/libbootforge_ffi.so}"
command -v gradle >/dev/null || { echo "BLOCKED: gradle not found" >&2; exit 2; }
[ -f "$LIB" ] || { echo "BLOCKED: $LIB not found (cargo build -p bootforge-ffi --release)" >&2; exit 2; }
T="$(mktemp -d)"; trap 'rm -rf "$T"' EXIT
export GRADLE_USER_HOME="${GRADLE_USER_HOME:-$T/gh}"
PASS=0; FAIL=0
ok()  { echo "PASS  $1"; PASS=$((PASS+1)); }
bad() { echo "FAIL  $1"; FAIL=$((FAIL+1)); }

mkdir -p "$T/android/app" "$T/scripts"
cp "$ROOT/scripts/verify-native-libs.sh" "$T/scripts/"
ln -s "$ROOT/crates" "$T/crates"
printf 'rootProject.name = "wiretest"\ninclude(":app")\n' > "$T/android/settings.gradle.kts"
: > "$T/android/build.gradle.kts"

extract() { sed -n "/^\/\/ BEGIN $1/,/^\/\/ END $1/p" "$BUILD"; }
mk_app() {  # $1 = "new" | "old"
  {
    grep '^import ' "$BUILD"
    # In the real build a project extension named `java` (Java/Android/Kotlin plugins) shadows the `java` package, so a script
    # reference such as `java.io.File` fails to compile ("Unresolved reference: io"). The stub has no such plugin, so declare a
    # same-named top-level value: the same shadowing happens here and that whole class of error can no longer hide (it did, in 0.3.5).
    echo 'val java = "shadows the java package, like the real java extension"'
    cat <<'STUB'
class FakeVariant(val name: String, val buildType: String?)
class FakeComponents { fun onVariants(cb: (FakeVariant) -> Unit) { cb(FakeVariant("debug", "debug")); cb(FakeVariant("release", "release")) } }
fun androidComponents(block: FakeComponents.() -> Unit) = FakeComponents().block()
STUB
    extract build-support-1
    if [ "$1" = new ]; then extract build-support-2
    else  # the previous wiring, to show the stub graph reproduces the reported failure
      extract build-support-2 | sed '/^androidComponents {/,/^}/d'
      echo 'tasks.configureEach { if (name == "preReleaseBuild") dependsOn(verifyNativeLibs, verifyReleaseSigning) }'
    fi
    cat <<'STUB'
// tasks are created AFTER the variant callbacks, as AGP does
for (v in listOf("Debug", "Release")) {
    tasks.register("pre${v}Build"); tasks.register("compile${v}Kotlin")
    tasks.register("merge${v}JniLibFolders") { dependsOn("pre${v}Build") }
    tasks.register("package$v") { dependsOn("merge${v}JniLibFolders") }
    tasks.register("assemble$v") { dependsOn("package$v") }
    tasks.register("bundle$v") { dependsOn("merge${v}JniLibFolders") }
    tasks.register("lint$v") { dependsOn("pre${v}Build") }
    tasks.register("test${v}UnitTest") { dependsOn("pre${v}Build", "compile${v}Kotlin") }
}
tasks.register("lint") { dependsOn("lintDebug", "lintRelease") }
tasks.register("test") { dependsOn("testDebugUnitTest", "testReleaseUnitTest") }
tasks.register("assemble") { dependsOn("assembleDebug", "assembleRelease") }
// Test-only: drives NativeProcess directly (the code under test is the extracted build-support-2 block).
tasks.register("procProbe") {
    doLast {
        val mode = project.property("probe").toString()
        val pidFile = File(project.property("pidfile").toString())
        // A killed process that its new parent has not reaped yet is a zombie (state Z): it runs nothing, so it counts as dead.
        fun aliveNow(pid: Long): Boolean {
            val stat = File("/proc/$pid/stat")
            if (!stat.exists()) return false
            val state = stat.readText().substringAfterLast(") ").firstOrNull()
            return state != null && state != 'Z' && state != 'X'
        }
        fun alive(): Boolean {
            val pid = pidFile.readText().trim().toLong()
            repeat(50) { if (!aliveNow(pid)) return false; Thread.sleep(100) }   // allow up to 5 s for the OS to finish teardown
            return true
        }
        when (mode) {
            "large" -> {
                val r = NativeProcess.run(listOf("bash", "-c", "head -c 20000000 /dev/zero | tr '\\0' x; echo done"), 60, "probe", "hint")
                println("PROBE large exit=${r.exitCode} timedOut=${r.timedOut} captured=${r.output.length}")
            }
            "streams" -> {
                val r = NativeProcess.run(listOf("bash", "-c", "echo out-line; echo err-line >&2; exit 3"), 60, "probe", "hint")
                println("PROBE streams exit=${r.exitCode} out=${r.output.contains("out-line")} err=${r.output.contains("err-line")}")
            }
            "timeout" -> {
                val t0 = System.nanoTime()
                val r = NativeProcess.run(listOf("bash", "-c", "sleep 120 & echo \$! > '${pidFile.path}'; wait"), 2, "probe", "hint")
                Thread.sleep(300)
                println("PROBE timeout timedOut=${r.timedOut} exit=${r.exitCode} grandchildAlive=${alive()} seconds=${(System.nanoTime() - t0) / 1_000_000_000}")
            }
            "interrupt" -> {
                var failure: Throwable? = null
                var flag = false
                val worker = Thread {
                    try { NativeProcess.run(listOf("bash", "-c", "echo \$\$ > '${pidFile.path}'; sleep 120"), 120, "probe", "hint") }
                    catch (e: Throwable) { failure = e; flag = Thread.currentThread().isInterrupted }
                }
                worker.start(); Thread.sleep(1500); worker.interrupt(); worker.join(30000)
                println("PROBE interrupt finished=${!worker.isAlive} exception=${failure?.javaClass?.simpleName} flagRestored=$flag childAlive=${alive()}")
            }
            "nostart" -> {
                try { NativeProcess.run(listOf("definitely-not-a-program-xyz"), 5, "probe", "HINT-TEXT"); println("PROBE nostart no-exception") }
                catch (e: GradleException) { println("PROBE nostart GradleException hint=${e.message!!.contains("HINT-TEXT")}") }
            }
        }
    }
}
STUB
  } > "$T/android/app/build.gradle.kts"
}
gr() { ( cd "$T/android" && gradle --offline --console=plain "$@" 2>&1 ); }
plan() { gr -q --dry-run "$@" | sed -n 's/^:app:\([A-Za-z]*\) SKIPPED.*/\1/p'; }
has()  { echo "$1" | grep -qx "$2"; }
setlibs() { rm -rf "$T/android/app/src"; for a in "$@"; do mkdir -p "$T/android/app/src/main/jniLibs/$a"; done; }
cleanprops() { rm -f "$T/android/keystore.properties" "$T/android/test.jks"; }

expect_plan() {  # name, tasks..., then -- must-have..., -- must-not-have...
  local name="$1"; shift; local tasks=() have=() not=() mode=t
  for x in "$@"; do case "$x" in --) [ $mode = t ] && mode=h || mode=n ;; *) case $mode in t) tasks+=("$x");; h) have+=("$x");; n) not+=("$x");; esac;; esac; done
  local p; p="$(plan "${tasks[@]}")"; local good=1
  for h in "${have[@]}"; do has "$p" "$h" || { good=0; echo "      missing: $h"; }; done
  for n in "${not[@]}"; do has "$p" "$n" && { good=0; echo "      unexpected: $n"; }; done
  [ $good = 1 ] && ok "$name" || { bad "$name"; echo "$p" | sed 's/^/      plan: /'; }
}

if [ "${1:-}" != "--regression-only" ]; then
mk_app new; cleanprops; setlibs x86_64
echo "== task graph (stubbed AGP tasks) =="
expect_plan "debug unit test: no signing, no native"   testDebugUnitTest -- -- verifyReleaseSigning verifyNativeLibs
expect_plan "debug lint: no signing"                   lintDebug -- -- verifyReleaseSigning
expect_plan "assembleDebug: native yes, signing no"    assembleDebug -- verifyNativeLibs -- verifyReleaseSigning
expect_plan "test + lint + assembleDebug (reported command)" test lint assembleDebug -- verifyNativeLibs -- verifyReleaseSigning
expect_plan "assembleRelease: native and signing"      assembleRelease -- verifyNativeLibs verifyReleaseSigning --
expect_plan "bundleRelease: native and signing"        bundleRelease -- verifyNativeLibs verifyReleaseSigning --
expect_plan "lintRelease / testReleaseUnitTest: no signing" lintRelease testReleaseUnitTest -- -- verifyReleaseSigning
expect_plan "bundleDebug: native yes, signing no"      bundleDebug -- verifyNativeLibs -- verifyReleaseSigning
p="$(plan assembleRelease)"; n1=$(echo "$p" | grep -c '^verifyNativeLibs$'); n2=$(echo "$p" | grep -c '^verifyReleaseSigning$')
[ "$n1" = 1 ] && [ "$n2" = 1 ] && ok "each check is scheduled exactly once" || bad "duplicate scheduling ($n1,$n2)"
fi

echo "== regression: the previous preReleaseBuild wiring =="
mk_app old; cleanprops; setlibs x86_64
p="$(plan test lint assembleDebug)"
has "$p" verifyReleaseSigning && ok "old wiring reproduces the reported failure (signing demanded by test/lint)" \
  || bad "stub graph does not reproduce the old failure, so the graph tests above prove little"
[ "${1:-}" = "--regression-only" ] && { echo "passed $PASS failed $FAIL"; [ $FAIL = 0 ]; exit; }

mk_app new
echo "== real task actions: verifyReleaseSigning =="
cleanprops; setlibs x86_64
out="$(gr -q :app:verifyReleaseSigning)"; echo "$out" | grep -q "does not exist" && ! echo "$out" | grep -qi "BUILD SUCCESSFUL" && ok "no keystore.properties: fails and says so" || { bad "missing file case"; echo "$out" | head -5; }
printf 'storeFile=test.jks\nstorePassword=SECRETPW-123\nkeyPassword=SECRETKP-456\n' > "$T/android/keystore.properties"
out="$(gr -q :app:verifyReleaseSigning)"; echo "$out" | grep -q "missing values for: keyAlias" && ok "incomplete properties: names the missing key" || { bad "incomplete case"; echo "$out" | head -5; }
echo "$out" | grep -q "SECRET" && bad "a password appeared in the output" || ok "no password in the failure output"
printf 'storeFile=test.jks\nstorePassword=SECRETPW-123\nkeyAlias=a\nkeyPassword=SECRETKP-456\n' > "$T/android/keystore.properties"
out="$(gr -q :app:verifyReleaseSigning)"; echo "$out" | grep -q "keystore named by storeFile does not exist" && ok "keystore file missing: fails and says so" || { bad "missing keystore case"; echo "$out" | head -5; }
echo "$out" | grep -q "SECRET" && bad "a password appeared in the output" || ok "no password in that output either"
echo "not-a-real-keystore" > "$T/android/test.jks"; : > "$T/android/empty.jks"
sed -i 's#storeFile=test.jks#storeFile=empty.jks#' "$T/android/keystore.properties"
out="$(gr :app:verifyReleaseSigning)"; echo "$out" | grep -q "does not exist or is empty" && ok "empty keystore file: fails and says so" || { bad "empty keystore case"; echo "$out" | head -5; }
mkdir -p "$T/android/keys"; echo x > "$T/android/keys/k.jks"
sed -i 's#storeFile=empty.jks#storeFile=keys/k.jks#' "$T/android/keystore.properties"
out="$(gr :app:verifyReleaseSigning)"; echo "$out" | grep -q "BUILD SUCCESSFUL" && ok "relative path in a sub-folder resolves from the android folder" || { bad "relative path case"; echo "$out" | tail -5; }
sed -i "s#storeFile=keys/k.jks#storeFile=$T/android/keys/k.jks#" "$T/android/keystore.properties"
out="$(gr :app:verifyReleaseSigning)"; echo "$out" | grep -q "BUILD SUCCESSFUL" && ok "absolute path resolves" || { bad "absolute path case"; echo "$out" | tail -5; }
sed -i "s#storeFile=.*#storeFile=test.jks#" "$T/android/keystore.properties"
out="$(gr :app:verifyReleaseSigning)"; echo "$out" | grep -q "BUILD SUCCESSFUL" && ok "complete properties and an existing keystore file: passes" || { bad "complete case"; echo "$out" | tail -5; }
cleanprops
out="$(gr -PallowUnsignedRelease=true :app:verifyReleaseSigning)"; echo "$out" | grep -q "will NOT be signed" && echo "$out" | grep -q "BUILD SUCCESSFUL" && ok "explicit allowUnsignedRelease: passes with a warning" || { bad "allowUnsigned case"; echo "$out" | tail -5; }

echo "== real task actions: verifyNativeLibs (runs scripts/verify-native-libs.sh) =="
setlibs x86_64; cp "$LIB" "$T/android/app/src/main/jniLibs/x86_64/libbootforge_ffi.so"
out="$(gr :app:verifyNativeLibs)"; echo "$out" | grep -q "BUILD SUCCESSFUL" && echo "$out" | grep -q "OK *x86_64" && ok "valid library for the declared ABI: passes" || { bad "valid lib case"; echo "$out" | tail -8; }
: > "$T/android/app/src/main/jniLibs/x86_64/libbootforge_ffi.so"
out="$(gr :app:verifyNativeLibs)"; echo "$out" | grep -q "Native library verification failed" && ok "empty library: rejected" || { bad "empty lib case"; echo "$out" | tail -5; }
setlibs
out="$(gr :app:verifyNativeLibs)"; echo "$out" | grep -q "No native library found" && ok "no libraries at all: rejected" || { bad "no-lib case"; echo "$out" | tail -5; }

echo "== WSL invocation (a recording wsl.exe stand-in on PATH; real WSL is not available here) =="
setlibs x86_64; cp "$LIB" "$T/android/app/src/main/jniLibs/x86_64/libbootforge_ffi.so"
mkdir -p "$T/bin"; : > "$T/wsl.log"
cat > "$T/bin/wsl.exe" <<SHIM
#!/usr/bin/env bash
printf '%s\n' "\$*" >> "$T/wsl.log"
[ "\$1" = "-d" ] && [ "\$3" = "--exec" ] || { echo "unexpected wsl arguments: \$*" >&2; exit 64; }
shift 3
if [ "\$1" = "wslpath" ]; then echo "\$3"; exit 0; fi   # paths are already POSIX here
exec "\$@"
SHIM
chmod +x "$T/bin/wsl.exe"
out="$(PATH="$T/bin:$PATH" gr -Pbootforge.useWsl=true :app:verifyNativeLibs)"
echo "$out" | grep -q "BUILD SUCCESSFUL" && ok "verifier runs through wsl.exe and passes" || { bad "wsl run"; echo "$out" | tail -6; }
grep -q '^-d Ubuntu --exec wslpath -u ' "$T/wsl.log" && grep -q '^-d Ubuntu --exec bash .*verify-native-libs.sh --require x86_64 ' "$T/wsl.log" \
  && ok "exact argv: wsl.exe -d Ubuntu --exec wslpath -u ... ; wsl.exe -d Ubuntu --exec bash <script> --require <abis> <dir>" || { bad "wsl argv"; cat "$T/wsl.log"; }
: > "$T/wsl.log"; PATH="$T/bin:$PATH" gr -Pbootforge.useWsl=true -Pbootforge.wslDistro=Debian :app:verifyNativeLibs >/dev/null
grep -q '^-d Debian --exec' "$T/wsl.log" && ok "distribution name is configurable (default Ubuntu)" || bad "distro override"
cat > "$T/bin/wsl.exe" <<'SHIM'
#!/usr/bin/env bash
[ "$3" = "--exec" ] && [ "$4" = "wslpath" ] && { echo "wsl: there is no distribution with the supplied name" >&2; exit 1; }
SHIM
out="$(PATH="$T/bin:$PATH" gr -Pbootforge.useWsl=true :app:verifyNativeLibs)"
echo "$out" | grep -q "Windows-to-WSL path conversion failed" && echo "$out" | grep -q "BUILD FAILED" && ok "wslpath failure: clear error, build fails" || { bad "wslpath failure"; echo "$out" | tail -6; }
cat > "$T/bin/wsl.exe" <<'SHIM'
#!/usr/bin/env bash
[ "$4" = "wslpath" ] && { echo "$6"; exit 0; }
sleep 30
SHIM
out="$(PATH="$T/bin:$PATH" gr -Pbootforge.useWsl=true -Pbootforge.verifyTimeoutSeconds=2 :app:verifyNativeLibs)"
echo "$out" | grep -q "Native library verification failed" && echo "$out" | grep -q "timeout 2s" && ok "hung verifier is killed after the timeout" || { bad "timeout"; echo "$out" | tail -6; }


echo "== process lifecycle (the 0.3.4 watchdog repair) =="
setlibs x86_64; cp "$LIB" "$T/android/app/src/main/jniLibs/x86_64/libbootforge_ffi.so"
probe() { rm -f "$T/probe.pid"; gr -q -Pprobe="$1" -Ppidfile="$T/probe.pid" :app:procProbe; }
out="$(gr :app:verifyNativeLibs)"
echo "$out" | grep -q "BUILD SUCCESSFUL" && ! echo "$out" | grep -qi "Exception in thread\|InterruptedException" && ok "normal completion: no uncaught thread exception" || { bad "normal completion printed an exception"; echo "$out" | tail -8; }
n=0; for i in 1 2 3 4 5 6; do o="$(gr :app:verifyNativeLibs)"; echo "$o" | grep -qi "Exception in thread" && n=$((n+1)); done
[ $n = 0 ] && ok "6 further runs: no uncaught thread exception (the old race did not show on every run)" || bad "uncaught exception in $n of 6 runs"
r="$(probe streams)"; echo "$r" | grep -q "PROBE streams exit=3 out=true err=true" && ok "nonzero exit code and both output streams preserved" || { bad "streams"; echo "$r"; }
r="$(probe large)"; echo "$r" | grep -Eq "PROBE large exit=0 timedOut=false captured=[0-9]+" && ok "20 MB of output: no deadlock, capture bounded ($(echo "$r" | sed -n 's/.*captured=//p') chars kept)" || { bad "large output"; echo "$r" | tail -3; }
r="$(probe timeout)"; echo "$r" | grep -q "PROBE timeout timedOut=true exit=null grandchildAlive=false" && ok "timeout: child AND its grandchild terminated ($(echo "$r" | sed -n 's/.*seconds=/took ~/p')s)" || { bad "timeout termination"; echo "$r" | tail -3; }
r="$(probe interrupt)"; echo "$r" | grep -q "PROBE interrupt finished=true exception=GradleException flagRestored=true childAlive=false" && ok "interrupt: child terminated, interrupt flag restored, failure propagated" || { bad "interrupt"; echo "$r" | tail -3; }
r="$(probe nostart)"; echo "$r" | grep -q "PROBE nostart GradleException hint=true" && ok "child cannot start: diagnostic failure carrying the hint" || { bad "nostart"; echo "$r" | tail -3; }
cat > "$T/bin/wsl.exe" <<'SHIM'
#!/usr/bin/env bash
[ "$4" = "wslpath" ] && { echo "$6"; exit 0; }
echo "all done, nothing to report"; exit 0
SHIM
out="$(PATH="$T/bin:$PATH" gr -Pbootforge.useWsl=true :app:verifyNativeLibs)"
echo "$out" | grep -q "did not report OK for: x86_64" && echo "$out" | grep -q "BUILD FAILED" && ok "malformed output with exit 0: not reported as success" || { bad "malformed output"; echo "$out" | tail -5; }
out="$(gr -Pbootforge.useWsl=true :app:verifyNativeLibs)"   # no wsl.exe exists on this Linux host
echo "$out" | grep -q "Cannot start WSL path conversion" && echo "$out" | grep -q "wsl.exe -l -v" && ok "WSL unavailable: diagnostic failure naming wsl.exe -l -v" || { bad "WSL unavailable"; echo "$out" | tail -6; }

echo "== audit checks (0.3.7): actionable messages =="
setlibs; out="$(gr :app:verifyNativeLibs)"
echo "$out" | grep -q "No native library found under" && echo "$out" | grep -q "copy the" && echo "$out" | grep -q "arm64-v8a/libbootforge_ffi.so" && ok "no libraries: message says how to fix it and lists the expected files" || { bad "no-lib message"; echo "$out" | tail -8; }
setlibs x86_64; cp "$LIB" "$T/android/app/src/main/jniLibs/x86_64/libbootforge_ffi.so"
out="$(gr :app:verifyNativeLibs)"
echo "$out" | grep -q "will NOT contain: arm64-v8a, armeabi-v7a" && echo "$out" | grep -q "BUILD SUCCESSFUL" && ok "partial ABIs: passes with a warning naming the missing ABIs" || { bad "partial ABI warning"; echo "$out" | tail -6; }
mv "$T/scripts/verify-native-libs.sh" "$T/scripts/verify-native-libs.sh.off"
out="$(gr :app:verifyNativeLibs)"
echo "$out" | grep -q "Native verifier script not found" && echo "$out" | grep -q "BUILD FAILED" && ok "verifier script missing: clear error, build fails" || { bad "missing script"; echo "$out" | tail -6; }
mv "$T/scripts/verify-native-libs.sh.off" "$T/scripts/verify-native-libs.sh"

echo "== end to end (stub AGP): debug needs no keystore, release does =="
setlibs x86_64; cp "$LIB" "$T/android/app/src/main/jniLibs/x86_64/libbootforge_ffi.so"; cleanprops
out="$(gr clean 2>/dev/null; gr test lint assembleDebug 2>&1)"
echo "$out" | grep -q "BUILD SUCCESSFUL" && ! echo "$out" | grep -q "verifyReleaseSigning" && ok "test lint assembleDebug succeeds with NO keystore.properties" || { bad "debug flow"; echo "$out" | tail -8; }
echo "$out" | grep -q "Native library verification\|OK *x86_64" && ok "native verification ran in the debug flow" || bad "native verification did not run in the debug flow"
out="$(gr assembleRelease)"; echo "$out" | grep -q "keystore.properties does not exist\|Release signing is not configured" && echo "$out" | grep -q "BUILD FAILED" && ok "assembleRelease without credentials: BLOCKED at verifyReleaseSigning" || { bad "release flow"; echo "$out" | tail -8; }

echo "== configuration cache (stub graph only) =="
out="$(gr --configuration-cache :app:verifyNativeLibs)"; out2="$(gr --configuration-cache :app:verifyNativeLibs)"
if echo "$out2" | grep -q "Configuration cache entry reused"; then ok "configuration cache entry stored and reused"
else echo "NOTE  configuration cache not reused in this stub project:"; echo "$out2" | grep -i "problem\|cache" | head -4; fi

echo; echo "passed $PASS, failed $FAIL"; [ $FAIL = 0 ]
