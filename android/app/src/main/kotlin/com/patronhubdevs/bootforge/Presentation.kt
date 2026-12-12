package com.patronhubdevs.bootforge

import java.util.Locale

/*
 * Pure presentation logic (no Android types), so it is covered by JVM unit tests.
 * Nothing here invents data: every value is derived from the operation record or the engine's JSON.
 */

/** The ways an operation can end. Exactly one applies to a finished [OperationState]; none is a generic "success". */
enum class Completion(val title: String) {
    WRITTEN_AND_VERIFIED("Written and verified"),
    WRITTEN_VERIFICATION_UNAVAILABLE("Written, not verified"),
    VERIFICATION_FAILED("Verification failed"),
    FAILED("Operation failed"),
    INTERRUPTED("Operation interrupted"),
    CANCELLED("Operation cancelled"),
}

/** Null while there is nothing finished to describe (idle or still running). */
fun completionOf(s: OperationState): Completion? = if (s.kind != OpKind.WRITE) null else when (s.status) {
    OpStatus.IDLE, OpStatus.RUNNING -> null
    OpStatus.INTERRUPTED -> Completion.INTERRUPTED
    OpStatus.CANCELLED -> Completion.CANCELLED
    OpStatus.FAILED -> Completion.FAILED
    OpStatus.SUCCEEDED -> when {
        s.outcome == null -> Completion.FAILED // a success record without an outcome cannot be trusted
        !s.outcome.verificationPerformed -> Completion.WRITTEN_VERIFICATION_UNAVAILABLE
        s.outcome.verified -> Completion.WRITTEN_AND_VERIFIED
        else -> Completion.VERIFICATION_FAILED
    }
}

/** Only a verified write is shown in the success colour. Everything else needs the user's attention. */
val Completion.isGood: Boolean get() = this == Completion.WRITTEN_AND_VERIFIED

/** The four things an error message must tell the user. */
data class Explanation(val whatFailed: String, val whatIsKnown: String, val driveState: String, val nextStep: String)

fun explain(s: OperationState): Explanation? {
    val kind = completionOf(s) ?: return null
    val e = s.error
    val written = if (e != null && e.bytesWritten > 0) e.bytesWritten else s.doneBytes
    return when (kind) {
        Completion.WRITTEN_AND_VERIFIED -> Explanation(
            "Nothing failed.",
            "Everything that was written was read back from the drive and matched the source. Boot has not been tested.",
            "The drive holds the new media.",
            "Eject the drive from your computer's side as usual and try booting from it. A successful boot is the only proof that it boots.",
        )
        Completion.WRITTEN_VERIFICATION_UNAVAILABLE -> Explanation(
            "Nothing failed, but the written data was not read back.",
            "The write finished and the drive acknowledged the cache flush it supports. The content has not been compared with the source.",
            "The drive holds the new media; its correctness is unverified.",
            "Write again with verification enabled if you need confidence in the result.",
        )
        Completion.VERIFICATION_FAILED -> Explanation(
            "The data read back from the drive differs from the source.",
            "The write finished, then the read-back comparison found a mismatch. The drive, its cable or port may be unreliable, or the drive may be a counterfeit with less real capacity than it reports.",
            "The drive's content is not trustworthy. Do not use it as boot media.",
            "Try another USB port or cable. If it fails again, treat the drive as faulty.",
        )
        Completion.FAILED -> Explanation(
            e?.let { "${it.cls}: ${it.message}" } ?: s.message.ifBlank { "The operation failed." },
            if (written > 0) "$written bytes had been recorded as written when it stopped." else "No data had been written when it stopped.",
            if (e?.targetModified == true || written > 0) "The drive may be partially overwritten and must not be used as boot media."
            else "The drive was not modified.",
            e?.recovery ?: "Check the diagnostics, reconnect the drive and try again.",
        )
        Completion.INTERRUPTED -> Explanation(
            "BootForge or the system stopped while the write was running.",
            "The last recorded progress was $written of ${s.totalBytes} bytes. The write is never resumed automatically.",
            "The drive is partially overwritten and must not be used as boot media.",
            "Select the drive again and write the image from the start.",
        )
        Completion.CANCELLED -> Explanation(
            "You cancelled the operation.",
            if (written > 0) "$written bytes had been written before it stopped." else "Cancellation was received before any data was written.",
            if (e?.targetModified == true || written > 0) "The drive is partially overwritten and must not be used as boot media." else "The drive was not modified.",
            "Write the image again if you still need the media.",
        )
    }
}

/** Throughput figures for the progress screen. `null` means "not enough data to say". */
data class TransferStats(val elapsedMs: Long, val bytesPerSecond: Double?, val etaSeconds: Long?)

const val MIN_RATE_WINDOW_MS = 3_000L
const val MIN_ETA_WINDOW_MS = 5_000L
const val MIN_ETA_BYTES = 8L shl 20

/**
 * Rate is measured over the current phase only (writing and verifying run at different speeds).
 * The ETA appears only after enough time and data, and never when it cannot be computed.
 */
fun transferStats(
    nowMs: Long, startedAtMs: Long, phaseStartedAtMs: Long, phaseStartBytes: Long, doneBytes: Long, totalBytes: Long,
): TransferStats {
    val elapsed = (nowMs - startedAtMs).coerceAtLeast(0)
    val window = nowMs - phaseStartedAtMs
    val moved = doneBytes - phaseStartBytes
    if (window < MIN_RATE_WINDOW_MS || moved <= 0) return TransferStats(elapsed, null, null)
    val rate = moved * 1000.0 / window
    val remaining = totalBytes - doneBytes
    val eta = if (window >= MIN_ETA_WINDOW_MS && moved >= MIN_ETA_BYTES && remaining > 0 && rate > 0)
        Math.ceil(remaining / rate).toLong() else null
    return TransferStats(elapsed, rate, eta)
}

fun formatDuration(totalSeconds: Long): String {
    val s = totalSeconds.coerceAtLeast(0)
    val h = s / 3600; val m = (s % 3600) / 60; val sec = s % 60
    return if (h > 0) String.format(Locale.US, "%d:%02d:%02d", h, m, sec) else String.format(Locale.US, "%d:%02d", m, sec)
}

fun formatRate(bytesPerSecond: Double?): String =
    if (bytesPerSecond == null) "measuring…" else String.format(Locale.US, "%.1f MiB/s", bytesPerSecond / (1 shl 20))

fun percentText(done: Long, total: Long): String =
    if (total <= 0) "0.0%" else String.format(Locale.US, "%.1f%%", (done.coerceIn(0, total) * 100.0) / total)

/** Inputs for the shareable report. Deliberately has no field for serial numbers, URIs or file contents. */
data class ReportInput(
    val appVersion: String,
    val appBuild: String,
    val androidSdk: Int,
    val engineVersion: String?,
    val state: OperationState,
    val probe: DeviceProbe?,
    val analysis: ImageAnalysis?,
    val extraLog: List<String>,
)

const val REPORT_MAX_LOG_LINES = 200
const val REPORT_MAX_LINE_CHARS = 200
const val REPORT_MAX_CHARS = 24_000

/**
 * Plain-text report for the user to share on purpose. Bounded in size, control characters stripped,
 * and the drive serial and image file name removed even if they appear inside engine log lines.
 */
fun buildDiagnosticReport(i: ReportInput): String {
    val secrets = listOfNotNull(i.probe?.serial?.takeIf { it.length >= 3 }, i.state.imageName.takeIf { it.length >= 3 })
    fun clean(t: String): String {
        var r = t.filter { !it.isISOControl() || it == ' ' }
        for (sec in secrets) r = r.replace(sec, if (sec == i.probe?.serial) "[serial]" else "[image]")
        return if (r.length > REPORT_MAX_LINE_CHARS) r.take(REPORT_MAX_LINE_CHARS) + "…" else r
    }
    val sb = StringBuilder()
    fun line(s: String = "") { sb.append(clean(s)).append('\n') }
    val st = i.state
    line("PatronHubDevs BootForge diagnostic report")
    line("App: ${i.appVersion} (build ${i.appBuild}), Android API ${i.androidSdk}")
    line("Native engine: ${i.engineVersion ?: "not loaded"}")
    line("Contains no drive serial number, no image name and no file contents.")
    line()
    line("== Operation ==")
    line("Kind: ${st.kind.name}  State: ${st.status.name}  Result: ${if (st.kind == OpKind.CAPACITY_TEST) (st.capacity?.let { capacityVerdictOf(it)?.title } ?: "n/a") else (completionOf(st)?.title ?: "n/a")}")
    st.capacity?.let {
        line("Capacity test: ${it.mode}  Verdict: ${it.verdict}  Failure: ${it.failure ?: "none"}")
        line("Reported: ${it.reportedBytes} bytes  Tested: ${it.bytesTested} bytes  First bad block: ${it.firstBadLba ?: "none"}")
        line("Real size: ${it.realBytes ?: "unknown"}  Range: ${it.realBytesMin ?: "-"}..${it.realBytesMax ?: "-"}")
    }
    line("Phase: ${st.phase}  Bytes: ${st.doneBytes} of ${st.totalBytes}")
    explain(st)?.let {
        line("What failed: ${it.whatFailed}")
        line("What is known: ${it.whatIsKnown}")
        line("Drive state: ${it.driveState}")
        line("Next step: ${it.nextStep}")
    }
    st.outcome?.let {
        line("Method: ${it.method}  Verified: ${it.verified}  Verification performed: ${it.verificationPerformed}")
        line("Seconds: ${"%.1f".format(Locale.US, it.seconds)}  Rate: ${"%.1f".format(Locale.US, it.mibPerSecond)} MiB/s  Boot tested: ${it.bootTested}")
    }
    line()
    line("== Image ==")
    i.analysis?.let {
        line("Size: ${it.sizeBytes}  Container: ${it.container}  OS: ${it.os}  Partition table: ${it.hybrid}")
        line("Compatibility: ${it.compatibility}")
        line(it.compatibilityExplanation)
        it.reasons.forEach { r -> line("- $r") }
        it.classification?.let { c ->
            line("Class: ${c.mediaClass}  Confidence: ${c.confidence}${c.family?.let { f -> "  Family hint: $f" } ?: ""}")
            shareableEvidence(c).forEach { e -> line("  evidence: $e") }
            c.limitations.forEach { l -> line("  limitation: $l") }
        }
    } ?: line("No image analysed.")
    line()
    line("== Drive ==")
    i.probe?.let {
        line("USB ID: ${it.vendorId?.let { v -> "%04x".format(v) } ?: "?"}:${it.productId?.let { p -> "%04x".format(p) } ?: "?"}")
        line("Reported capacity: ${it.capacityBytes} bytes, logical block ${it.blockSize}, cache sync: ${it.syncCacheSupported}, write-protected: ${it.writeProtected ?: "unknown"}")
        line("Eligible: ${it.eligible}${it.ineligibleReason?.let { r -> " ($r)" } ?: ""}")
    } ?: line("No drive probed.")
    line()
    val logs = (i.probe?.log.orEmpty().map { "probe: $it" } + i.state.outcome?.log.orEmpty().map { "write: $it" } +
        i.state.capacity?.log.orEmpty().map { "capacity: $it" } + i.extraLog)
    // Keep the newest lines (the end of a log is where a failure shows), within both the line
    // and the character budget; the oldest lines are dropped first.
    val budget = REPORT_MAX_CHARS - sb.length - 200
    val kept = ArrayDeque<String>()
    var used = 0
    for (raw in logs.asReversed()) {
        if (kept.size >= REPORT_MAX_LOG_LINES) break
        val c = clean(raw)
        if (used + c.length + 1 > budget) break
        kept.addFirst(c); used += c.length + 1
    }
    line("== Log (${kept.size} of ${logs.size} lines, newest kept) ==")
    kept.forEach { sb.append(it).append('\n') }
    val out = sb.toString()
    return if (out.length > REPORT_MAX_CHARS) out.take(REPORT_MAX_CHARS) + "\n[report truncated]\n" else out
}

/** Plain-language name for the engine's media class. Unknown values are shown as received, never upgraded. */
fun mediaClassLabel(c: String): String = when (c) {
    "VERIFIED_HYBRID" -> "Hybrid image (partition table checked)"
    "WINDOWS_INSTALLER" -> "Windows installation media"
    "WINPE_COMPATIBLE" -> "Windows PE / recovery environment"
    "RESCUE_MEDIA" -> "Rescue or diagnostic environment"
    "NON_HYBRID_BOOTABLE" -> "Bootable ISO without a hybrid partition table"
    "UNSUPPORTED" -> "Recognised, but not usable by this version"
    "UNKNOWN" -> "Not recognised"
    else -> c
}

fun confidenceLabel(c: String): String = when (c) {
    "HIGH" -> "High confidence"
    "MEDIUM" -> "Medium confidence"
    "LOW" -> "Low confidence"
    else -> c
}

/** One-line summary used by the analysis screen: class, confidence and the family hint when there is one. */
fun classificationSummary(c: MediaClassification): String {
    val family = c.family?.let { " - $it (name hint)" } ?: ""
    return "${mediaClassLabel(c.mediaClass)}$family. ${confidenceLabel(c.confidence)}. Based on the image structure; it does not prove the drive will boot."
}

/** Evidence for a shareable report: the volume label can carry free text, so it is left out there. */
fun shareableEvidence(c: MediaClassification): List<String> = c.evidence.filterNot { it.startsWith("volume label:") }

/** Plain-language name for a boot environment id from the engine. An image can have several. */
fun environmentLabel(id: String): String = when (id) {
    "WINDOWS_PE_BOOT_SET" -> "Windows boot manager with its own WIM images (Windows PE style)"
    "WINDOWS_SETUP" -> "Windows Setup install image"
    "GRUB_MENU" -> "GRUB boot menu"
    "SYSLINUX_MENU" -> "SYSLINUX / ISOLINUX boot menu"
    "LINUX_DISTRIBUTION_LAYOUT" -> "Linux distribution file layout"
    else -> id
}

/** The environments found, joined for one line; empty when none were found. */
fun environmentsLine(c: MediaClassification): String = c.environments.joinToString("; ") { environmentLabel(it) }

/**
 * The answer to "can BootForge write this?", separate from what the image is. A recognised image type never
 * implies it can be written: only a selected, implemented strategy does.
 */
fun writeVerdict(a: ImageAnalysis): String {
    val name = a.strategy?.selectedName
    return when {
        a.executable && name != null -> "BootForge can write this image using: $name."
        a.executable -> "BootForge can write this image (${methodWord(a.method)})."
        else -> "BootForge cannot write this image. Nothing will be written."
    }
}

private fun methodWord(m: String?) = when (m) {
    "RawWrite" -> "raw write"
    "IsoExtract" -> "file extraction"
    else -> "no method"
}

/** Strategies whose input matches the image but which this build does not contain, each with what blocks it. */
fun missingStrategyLines(a: ImageAnalysis): List<String> =
    a.strategy?.candidates.orEmpty()
        .filter { it.applies && it.status == "NOT_IMPLEMENTED" }
        .map { "This layout would need \"${it.name}\", which is not in this version: ${it.blockedBy ?: "no reason recorded"}" }

/** What the prepared media would provide per firmware, or why there is nothing to describe. */
fun firmwareLines(a: ImageAnalysis): List<Pair<String, String>> {
    val p = a.profileDetail
    return if (a.executable && p != null) {
        listOf("Legacy BIOS" to p.biosBoot, "UEFI" to p.uefiBoot, "Secure Boot" to p.secureBoot)
    } else {
        listOf("Firmware" to "Not applicable: nothing will be written for this image.")
    }
}

/** Verification is a separate stage from analysis and says what has not happened yet. */
const val VERIFICATION_NOTE =
    "Verification: nothing has been written, read back or booted yet. Analysis never proves that a drive will boot."

/**
 * Why "Review and create" is unavailable, in plain words, or null when it is available.
 * Order matters: the first missing prerequisite is the one the person can act on next.
 */
fun readinessHint(engineAvailable: Boolean, hasImage: Boolean, imageWritable: Boolean?, drivePicked: Boolean, driveChecked: Boolean, driveEligible: Boolean?): String? = when {
    !engineAvailable -> "The BootForge engine is unavailable, so nothing can be written."
    !hasImage -> "Choose an image first."
    imageWritable == false -> "BootForge cannot write this image. Choose a different image."
    !drivePicked -> "Choose a USB drive."
    !driveChecked -> "Select the drive again so BootForge can check it before writing."
    driveEligible == false -> "This drive cannot be used. See the reason under Choose USB drive."
    else -> null
}
