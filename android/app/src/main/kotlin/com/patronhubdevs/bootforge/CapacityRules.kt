package com.patronhubdevs.bootforge

import java.util.Locale

/**
 * Wording and arithmetic for the USB capacity check, kept free of Android types so it is unit-tested.
 *
 * The check measures one thing: whether the drive stores as much data as it reports. It cannot tell
 * whether the brand printed on a drive is genuine, and a failing genuine drive can look like a fake one.
 * Every text here keeps to that.
 */

const val CAPACITY_QUICK = "QUICK"
const val CAPACITY_FULL = "FULL"

/** Bytes written and read back by the quick test: up to 256 samples of 1 MiB. Keep in step with the engine. */
const val QUICK_TEST_BYTES = 256L shl 20

/** Used for time estimates only when no better rate is known. Slow on purpose, so the estimate is not too hopeful. */
const val ASSUMED_RATE_MIB_PER_S = 10.0

fun formatSize(n: Long): String {
    val u = arrayOf("B", "KiB", "MiB", "GiB", "TiB")
    var v = n.toDouble(); var i = 0
    while (v >= 1024 && i < u.lastIndex) { v /= 1024; i++ }
    return if (i == 0) "$n B" else String.format(Locale.US, "%.1f %s", v, u[i])
}

/** How much data a test of [mode] moves in each direction. */
fun capacityTestBytes(mode: String, capacityBytes: Long): Long =
    if (mode == CAPACITY_FULL) capacityBytes else minOf(capacityBytes, QUICK_TEST_BYTES)

/** Seconds for writing and then reading that much data at [mibPerSecond]. An estimate, never a promise. */
fun capacityEstimateSeconds(mode: String, capacityBytes: Long, mibPerSecond: Double = ASSUMED_RATE_MIB_PER_S): Long {
    val rate = if (mibPerSecond > 0.1) mibPerSecond else ASSUMED_RATE_MIB_PER_S
    val mib = capacityTestBytes(mode, capacityBytes) / (1024.0 * 1024.0)
    return Math.ceil(2 * mib / rate).toLong()
}

fun capacityEstimateText(mode: String, capacityBytes: Long): String {
    val s = capacityEstimateSeconds(mode, capacityBytes)
    val t = when {
        s < 90 -> "about ${s.coerceAtLeast(5)} seconds"
        s < 90 * 60 -> "about ${(s + 30) / 60} minutes"
        else -> String.format(Locale.US, "about %.1f hours", s / 3600.0)
    }
    return "Estimated $t at a typical slow-drive speed. Real time depends on the drive."
}

enum class CapacityVerdict(val code: String, val title: String) {
    VERIFIED_FULL("VERIFIED_FULL", "Capacity verified"),
    NO_PROBLEM_IN_SAMPLE("NO_PROBLEM_IN_SAMPLE", "No problem found in the tested areas"),
    CAPACITY_MISMATCH("CAPACITY_MISMATCH", "Capacity mismatch"),
}

fun capacityVerdictOf(o: CapacityOutcome): CapacityVerdict? = CapacityVerdict.values().firstOrNull { it.code == o.verdict }

/** What the result means, in plain words, including what it does not prove. */
fun capacityExplanation(o: CapacityOutcome): String = when (capacityVerdictOf(o)) {
    CapacityVerdict.VERIFIED_FULL ->
        "Every block of the drive (${formatSize(o.reportedBytes)}) was written and read back correctly. " +
            "The drive stores the capacity it reports. This does not prove the brand is genuine, and it says nothing about the drive's lifetime."
    CapacityVerdict.NO_PROBLEM_IN_SAMPLE ->
        "${formatSize(o.bytesTested)} spread over the drive was written and read back correctly. " +
            "A quick test checks only part of the drive, and some counterfeit drives pass it. Run the full test for a conclusive result."
    CapacityVerdict.CAPACITY_MISMATCH -> {
        val how = when (o.failure) {
            "ADDRESS_WRAP" -> "Data written beyond that point lands on top of data at the start of the drive."
            "NOT_STORED" -> "Data written beyond that point is silently thrown away."
            else -> "Data written beyond that point was not kept correctly."
        }
        val size = when {
            o.realBytes != null -> "reports ${formatSize(o.reportedBytes)} but only about ${formatSize(o.realBytes)} stores data correctly."
            o.realBytesMin != null && o.realBytesMax != null ->
                "reports ${formatSize(o.reportedBytes)} but stops storing data correctly somewhere between ${formatSize(o.realBytesMin)} and ${formatSize(o.realBytesMax)}."
            else -> "reports ${formatSize(o.reportedBytes)} but does not store all of it correctly."
        }
        "The drive $size $how Files saved past that point are lost or corrupt without any error. " +
            "This is the typical sign of a counterfeit drive; a failing genuine drive can look the same. Do not trust this drive with data you care about."
    }
    null -> "The result was not recognised. Do not rely on it."
}

/** What state the drive is left in, so the person knows what to do next. */
fun capacityDriveState(o: CapacityOutcome?): String = when {
    o?.verdict == CapacityVerdict.CAPACITY_MISMATCH.code ->
        "Erased. It has no partition table. A drive that reports a false size cannot be repaired by formatting; if you use it anyway, partition it only to the real size."
    else -> "Erased. It has no partition table. Format it on a computer, or write an image with BootForge."
}

/** Short status line for notifications and the persisted record. */
fun capacitySummaryLine(o: CapacityOutcome): String = when (capacityVerdictOf(o)) {
    CapacityVerdict.VERIFIED_FULL -> "Capacity verified: the drive stores the ${formatSize(o.reportedBytes)} it reports"
    CapacityVerdict.NO_PROBLEM_IN_SAMPLE -> "Quick test: no problem found in the tested areas (not a proof)"
    CapacityVerdict.CAPACITY_MISMATCH -> o.realBytes?.let { "Capacity mismatch: reports ${formatSize(o.reportedBytes)}, stores about ${formatSize(it)}" }
        ?: "Capacity mismatch: the drive does not store all of the ${formatSize(o.reportedBytes)} it reports"
    null -> "Capacity test finished with an unrecognised result"
}

/** The message kept when the app is stopped during a capacity test. */
fun capacityInterruptedMessage(devicePath: String): String =
    "The app or system stopped during the capacity test of $devicePath. The test did not finish, so it says nothing about the drive's real size. " +
        "The drive was being overwritten with test data and has no usable partition table. Format it on a computer, or write an image with BootForge, then run the test again."

fun capacityPhaseLabel(phase: Int): String = when (phase) {
    1 -> "Writing test data"
    2 -> "Flushing to the drive"
    3 -> "Reading back and comparing"
    4 -> "Cleaning up"
    else -> "Preparing"
}

/** Why the capacity test cannot start now, or null when it can. */
fun capacityBlockedReason(engineAvailable: Boolean, probed: Boolean, eligible: Boolean, reason: String?, busy: Boolean): String? = when {
    !engineAvailable -> "The BootForge engine is unavailable."
    busy -> "Another operation is running."
    !probed -> "Select the drive so BootForge can check it first."
    !eligible -> reason ?: "This drive cannot be tested."
    else -> null
}
