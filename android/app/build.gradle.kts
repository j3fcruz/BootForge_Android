import java.io.ByteArrayOutputStream
import java.io.IOException
import java.io.StringReader
import java.util.Properties
import java.util.concurrent.TimeUnit

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
    id("org.jetbrains.kotlin.plugin.compose")
}

// BEGIN build-support-1 (extracted verbatim by android/tools/test-gradle-wiring.sh)
// Release signing is read from keystore.properties (never committed):
//   storeFile=...  storePassword=...  keyAlias=...  keyPassword=...
// Native libraries come from scripts/build-android-native.sh. Only ABIs whose library is actually
// present are declared, so the APK never advertises an ABI it does not contain.
val jniLibsDir = file("src/main/jniLibs")
val supportedAbis = listOf("arm64-v8a", "armeabi-v7a", "x86_64")
val builtAbis = supportedAbis.filter { File(jniLibsDir, "$it/libbootforge_ffi.so").isFile }

// Read through a provider so Gradle tracks the file as a configuration input.
val requiredSigningKeys = listOf("storeFile", "storePassword", "keyAlias", "keyPassword")
val keystorePropsText = providers.fileContents(rootProject.layout.projectDirectory.file("keystore.properties")).asText
val keystoreProps = Properties().apply { keystorePropsText.orNull?.let { load(StringReader(it)) } }
val releaseSigningComplete = requiredSigningKeys.all { !keystoreProps.getProperty(it).isNullOrBlank() }
// END build-support-1

android {
    namespace = "com.patronhubdevs.bootforge"
    compileSdk = 35

    defaultConfig {
        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
        applicationId = "com.patronhubdevs.bootforge"
        minSdk = 26
        targetSdk = 35
        versionCode = 21
        versionName = "0.9.2"
        ndk { abiFilters += builtAbis }
    }

    signingConfigs {
        // Created only when all four values exist; verifyReleaseSigning explains exactly what is missing.
        if (releaseSigningComplete) {
            create("release") {
                storeFile = rootProject.file(keystoreProps.getProperty("storeFile").trim())
                storePassword = keystoreProps.getProperty("storePassword")
                keyAlias = keystoreProps.getProperty("keyAlias").trim()
                keyPassword = keystoreProps.getProperty("keyPassword")
            }
        }
    }

    buildTypes {
        release {
            isMinifyEnabled = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")
            signingConfigs.findByName("release")?.let { signingConfig = it }
        }
    }

    // Native libraries are produced by scripts/build-android-native.sh into this directory.
    sourceSets["main"].jniLibs.srcDirs("src/main/jniLibs")

    lint {
        abortOnError = true
        checkReleaseBuilds = true
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    kotlinOptions { jvmTarget = "17" }
    buildFeatures {
        compose = true
        buildConfig = true // BuildConfig.BUILD_TYPE feeds the About screen
    }
    packaging { jniLibs { useLegacyPackaging = false } }
}

// BEGIN build-support-2 (extracted verbatim by android/tools/test-gradle-wiring.sh)
/** Result of [NativeProcess.run]. [exitCode] is null when the process was killed because it timed out. */
class ProcessOutcome(val exitCode: Int?, val timedOut: Boolean, val output: String)

/**
 * Runs one child process with a deadline and deterministic cleanup. There is no watchdog thread: the calling
 * thread does a timed Process.waitFor, and one short-lived reader thread drains stdout+stderr so a chatty child
 * can never block on a full pipe. Every exit path (normal, timeout, interrupt, start failure) leaves no child
 * process running and no thread alive.
 */
object NativeProcess {
    private const val MAX_OUTPUT_BYTES = 1 shl 20   // keep the first 1 MiB; the rest is drained and discarded
    private const val GRACE_SECONDS = 5L

    fun run(command: List<String>, timeoutSeconds: Long, what: String, startHint: String): ProcessOutcome {
        val process = try {
            ProcessBuilder(command).redirectErrorStream(true).start()
        } catch (e: IOException) {
            throw GradleException("Cannot start $what: ${command.first()} could not be launched (${e.message}).\n$startHint", e)
        }
        val buffer = ByteArrayOutputStream()
        val reader = Thread({
            val chunk = ByteArray(8192)
            try {
                while (true) {
                    val n = process.inputStream.read(chunk)
                    if (n < 0) break
                    synchronized(buffer) { if (buffer.size() < MAX_OUTPUT_BYTES) buffer.write(chunk, 0, minOf(n, MAX_OUTPUT_BYTES - buffer.size())) }
                }
            } catch (_: IOException) {
                // The stream was closed because the process was terminated or the reader was abandoned; the
                // outcome is reported from the exit code, so there is nothing to propagate from here.
            }
        }, "bootforge-process-output").apply { isDaemon = true; start() }

        val timedOut = try {
            val expired = !process.waitFor(timeoutSeconds, TimeUnit.SECONDS)
            if (expired) terminate(process)
            joinReader(reader, process)
            expired
        } catch (e: InterruptedException) {
            Thread.currentThread().interrupt()           // restore the flag first
            terminate(process)                           // never leave the child behind
            throw GradleException("$what was interrupted; the child process was terminated.", e)
        } catch (e: Throwable) {
            terminate(process)
            throw e
        }
        val text = synchronized(buffer) { buffer.toString(Charsets.UTF_8) }
        return ProcessOutcome(if (timedOut) null else process.exitValue(), timedOut, text)
    }

    /** Ask the process and its descendants to stop, wait briefly, then force-kill what is left, and wait again. */
    private fun terminate(process: Process) {
        val family = (process.descendants().toList() + process.toHandle())
        family.forEach { it.destroy() }
        try {
            if (!process.waitFor(GRACE_SECONDS, TimeUnit.SECONDS)) {
                family.forEach { if (it.isAlive) it.destroyForcibly() }
                process.waitFor(GRACE_SECONDS, TimeUnit.SECONDS)
            }
        } catch (e: InterruptedException) {
            family.forEach { if (it.isAlive) it.destroyForcibly() }
            Thread.currentThread().interrupt()
        }
    }

    /** The reader ends when the pipe closes. If a surviving grandchild keeps the pipe open, stop waiting and close it. */
    private fun joinReader(reader: Thread, process: Process) {
        reader.join(GRACE_SECONDS * 1000)
        if (reader.isAlive) {
            try { process.inputStream.close() } catch (_: IOException) { }
            reader.join(GRACE_SECONDS * 1000)
        }
    }
}

// Verifies the staged native engine libraries. On Windows the bash verifier runs inside WSL (wsl.exe), because a
// bare `bash` on the Windows PATH may be Git Bash or absent; the Windows paths are converted with `wslpath`.
abstract class VerifyNativeLibs : DefaultTask() {
    @get:Input abstract val abis: ListProperty<String>
    @get:Input abstract val knownAbis: ListProperty<String>
    @get:Input abstract val wslDistro: Property<String>
    @get:Input abstract val hostIsWindows: Property<Boolean>
    @get:Input abstract val timeoutSeconds: Property<Long>
    @get:Internal abstract val jniLibsDir: DirectoryProperty
    @get:Internal abstract val verifierScript: RegularFileProperty

    private val wslHint get() =
        "Is WSL installed, and does the distribution '${wslDistro.get()}' exist? Check with: wsl.exe -l -v " +
            "(use -Pbootforge.wslDistro=<name> to select another distribution)."

    private fun convertWindowsPathToWsl(windowsPath: String): String {
        val normalizedPath = windowsPath.replace('\\', '/')
        val result = NativeProcess.run(
            listOf("wsl.exe", "-d", wslDistro.get(), "--exec", "wslpath", "-u", normalizedPath),
            timeoutSeconds.get(), "WSL path conversion", wslHint,
        )
        val output = result.output.trim()
        if (result.timedOut || result.exitCode != 0 || output.isBlank()) {
            throw GradleException(
                "Windows-to-WSL path conversion failed.\n" +
                    "Original path: $windowsPath\n" +
                    "Normalized path: $normalizedPath\n" +
                    (if (result.timedOut) "Timed out after ${timeoutSeconds.get()}s; the process was terminated.\n"
                    else "Exit code: ${result.exitCode}\n") +
                    "Output: $output",
            )
        }
        return output
    }

    @TaskAction
    fun verify() {
        val required = abis.get()
        val libs = jniLibsDir.get().asFile
        if (required.isEmpty()) {
            throw GradleException(
                "No native library found under $libs. Run scripts/build-android-native.sh first.\n" +
                    "Expected: ${knownAbis.get().joinToString(", ") { "$it/libbootforge_ffi.so" }} (at least one).\n" +
                    "The libraries are not part of the project zip. Either rebuild them with scripts/build-android-native.sh, or copy the " +
                    "app/src/main/jniLibs folder from a previous BootForge folder that already has them, then run Gradle again.",
            )
        }
        val scriptFile = verifierScript.get().asFile
        if (!scriptFile.isFile) {
            throw GradleException(
                "Native verifier script not found: ${scriptFile.normalize().path}\n" +
                    "It lives in the scripts folder next to the android folder (scripts/verify-native-libs.sh). " +
                    "Use the full source archive, or copy that folder next to android/; the android-only zip does not include it.",
            )
        }
        val script = scriptFile.toPath().normalize().toString()
        val libsPath = libs.toPath().normalize().toString()
        val command = if (hostIsWindows.get()) {
            val scriptWsl = convertWindowsPathToWsl(script)
            val jniLibsWsl = convertWindowsPathToWsl(libsPath)
            listOf("wsl.exe", "-d", wslDistro.get(), "--exec", "bash", scriptWsl, "--require", required.joinToString(","), jniLibsWsl)
        } else {
            listOf("bash", script, "--require", required.joinToString(","), libsPath)
        }
        val timeout = timeoutSeconds.get()
        val result = NativeProcess.run(
            command, timeout, "native library verification",
            if (hostIsWindows.get()) wslHint else "Is bash installed and on PATH?",
        )
        if (result.timedOut) {
            throw GradleException(
                "Native library verification failed (timeout ${timeout}s): the verifier did not finish in time and was " +
                    "terminated. Raise it with -Pbootforge.verifyTimeoutSeconds=<n> if the machine is slow.\n${result.output}",
            )
        }
        if (result.exitCode != 0) {
            throw GradleException("Native library verification failed (exit code ${result.exitCode}; timeout ${timeout}s):\n${result.output}")
        }
        // Exit code 0 is not enough on its own: every required ABI must be reported OK, or the output is not trusted.
        val missing = required.filter { abi -> result.output.lines().none { it.startsWith("OK") && it.contains("$abi:") } }
        if (missing.isNotEmpty()) {
            throw GradleException(
                "Native library verification failed: the verifier exited 0 but did not report OK for: ${missing.joinToString()}.\n${result.output}",
            )
        }
        logger.lifecycle(result.output)
        val absent = knownAbis.get().filter { it !in required }
        if (absent.isNotEmpty()) {
            logger.warn("Native libraries are present only for: ${required.joinToString(", ")}. The APK will NOT contain: ${absent.joinToString(", ")}.")
        }
    }
}

// Release artifacts must be signed with a key the maintainer supplies; there is no fallback key. Only the
// names of missing values are reported, never the values.
abstract class ValidateReleaseSigning : DefaultTask() {
    @get:Input abstract val allowUnsigned: Property<Boolean>
    @get:Input abstract val requiredKeys: ListProperty<String>
    @get:Internal abstract val propertiesFile: RegularFileProperty
    @get:Internal abstract val baseDir: DirectoryProperty

    @TaskAction
    fun validate() {
        if (allowUnsigned.get()) {
            logger.warn("allowUnsignedRelease=true: the release artifact will NOT be signed and cannot be installed.")
            return
        }
        val file = propertiesFile.get().asFile
        if (!file.isFile) {
            throw GradleException(
                "Release signing is not configured: ${file.path} does not exist.\n" +
                    "Create it with the properties ${requiredKeys.get().joinToString(", ")}. " +
                    "Nothing is signed with a default or debug key. (Debug builds do not need this file.)",
            )
        }
        val props = Properties().apply { file.inputStream().use { load(it) } }
        val missing = requiredKeys.get().filter { props.getProperty(it).isNullOrBlank() }
        if (missing.isNotEmpty()) {
            throw GradleException("${file.path} is missing values for: ${missing.joinToString(", ")}.")
        }
        val store = baseDir.get().asFile.resolve(props.getProperty("storeFile").trim())
        if (!store.isFile || store.length() == 0L) {
            throw GradleException(
                "The keystore named by storeFile does not exist or is empty: ${store.path}\n" +
                    "(Relative paths are resolved from ${baseDir.get().asFile.path}. In a .properties file write Windows " +
                    "paths with forward slashes or doubled backslashes.)",
            )
        }
    }
}

val verifyNativeLibs = tasks.register<VerifyNativeLibs>("verifyNativeLibs") {
    group = "verification"
    description = "Fails if the native engine is missing or invalid for any ABI that will be packaged."
    abis.set(builtAbis)
    knownAbis.set(supportedAbis)
    jniLibsDir.set(layout.projectDirectory.dir("src/main/jniLibs"))
    verifierScript.set(rootProject.layout.projectDirectory.file("../scripts/verify-native-libs.sh"))
    // WSL is used on Windows; -Pbootforge.useWsl=true/false overrides the detection.
    hostIsWindows.set(providers.gradleProperty("bootforge.useWsl").map { it == "true" }.orElse(System.getProperty("os.name").startsWith("Windows")))
    wslDistro.set(providers.gradleProperty("bootforge.wslDistro").orElse("Ubuntu"))
    timeoutSeconds.set(providers.gradleProperty("bootforge.verifyTimeoutSeconds").map { it.toLong() }.orElse(180L))
}

val verifyReleaseSigning = tasks.register<ValidateReleaseSigning>("verifyReleaseSigning") {
    group = "verification"
    description = "Fails if release signing credentials are missing or incomplete (override: -PallowUnsignedRelease=true)."
    allowUnsigned.set(providers.gradleProperty("allowUnsignedRelease").map { it == "true" }.orElse(false))
    requiredKeys.set(requiredSigningKeys)
    propertiesFile.set(rootProject.layout.projectDirectory.file("keystore.properties"))
    baseDir.set(rootProject.layout.projectDirectory)
}

// Wire per variant, to the tasks that actually consume the artifact:
//  * the native libraries are verified before they are merged into any APK or bundle (debug and release);
//  * release signing is validated only before a release APK/AAB is produced.
// Neither is attached to preReleaseBuild: that task also runs for lintRelease and testReleaseUnitTest,
// which is how `gradlew test lint assembleDebug` used to demand a release keystore.
androidComponents {
    onVariants { variant ->
        val cap = variant.name.replaceFirstChar { it.uppercase() }
        tasks.matching { it.name == "merge${cap}JniLibFolders" }.configureEach { dependsOn(verifyNativeLibs) }
        if (variant.buildType == "release") {
            tasks.matching { it.name == "package$cap" || it.name == "bundle$cap" }.configureEach { dependsOn(verifyReleaseSigning) }
        }
    }
}
// END build-support-2

dependencies {
    val composeBom = platform("androidx.compose:compose-bom:2024.12.01")
    implementation(composeBom)
    implementation("androidx.activity:activity-compose:1.9.3")
    implementation("androidx.lifecycle:lifecycle-viewmodel-compose:2.8.7")
    implementation("androidx.lifecycle:lifecycle-runtime-compose:2.8.7")
    implementation("androidx.compose.material3:material3")
    implementation("androidx.compose.ui:ui")
    implementation("androidx.compose.ui:ui-tooling-preview")
    implementation("androidx.core:core-ktx:1.15.0")
    debugImplementation("androidx.compose.ui:ui-tooling")

    testImplementation("junit:junit:4.13.2")
    // Supplies a real org.json implementation to local JVM unit tests. Android's android.jar only has
    // methods that throw "not mocked", which breaks every test that touches JSON.
    testImplementation("org.json:json:20240303")

    // Instrumentation tests (run on a device or emulator: ./gradlew connectedDebugAndroidTest).
    androidTestImplementation("androidx.test:runner:1.6.2")
    androidTestImplementation("androidx.test.ext:junit:1.2.1")
    androidTestImplementation("androidx.test:core-ktx:1.6.1")
}
