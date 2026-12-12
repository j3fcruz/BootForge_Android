package com.patronhubdevs.bootforge

import java.io.InputStream
import java.security.MessageDigest
import java.util.Locale

/**
 * Streaming file checksums. The file is read once, in fixed-size chunks, and fed to every selected
 * digest, so memory use does not depend on the file's size (an ISO can be several GiB).
 *
 * MD5 and SHA-1 are offered only because many download pages still publish them. They are not
 * collision-resistant; a match proves the download is intact, not that the publisher is trustworthy.
 * Prefer SHA-256.
 */
enum class ChecksumAlgo(val label: String, val javaName: String, val hexLength: Int, val legacy: Boolean) {
    SHA256("SHA-256", "SHA-256", 64, false),
    SHA1("SHA-1", "SHA-1", 40, true),
    MD5("MD5", "MD5", 32, true),
}

sealed class ChecksumOutcome {
    /** [hex] maps each requested algorithm to its lowercase hex digest. */
    data class Done(val bytes: Long, val hex: Map<ChecksumAlgo, String>) : ChecksumOutcome()
    data class Cancelled(val bytesRead: Long) : ChecksumOutcome()
    data class Failed(val message: String, val bytesRead: Long) : ChecksumOutcome()
}

const val CHECKSUM_BUFFER_BYTES = 1 shl 20

private fun toHex(b: ByteArray): String {
    val sb = StringBuilder(b.size * 2)
    for (x in b) sb.append(String.format(Locale.US, "%02x", x.toInt() and 0xFF))
    return sb.toString()
}

/**
 * Reads [input] to the end. [cancelled] is polled between chunks; [onProgress] receives the running byte count.
 * [input] is not closed here.
 */
fun computeChecksums(
    input: InputStream,
    algos: Set<ChecksumAlgo> = ChecksumAlgo.values().toSet(),
    bufferBytes: Int = CHECKSUM_BUFFER_BYTES,
    cancelled: () -> Boolean = { false },
    onProgress: (Long) -> Unit = {},
): ChecksumOutcome {
    if (algos.isEmpty()) return ChecksumOutcome.Failed("No checksum type was selected.", 0)
    val digests = algos.associateWith { MessageDigest.getInstance(it.javaName) }
    val buf = ByteArray(bufferBytes.coerceAtLeast(4096))
    var total = 0L
    try {
        while (true) {
            if (cancelled()) return ChecksumOutcome.Cancelled(total)
            val n = input.read(buf)
            if (n < 0) break
            if (n == 0) continue
            for (d in digests.values) d.update(buf, 0, n)
            total += n
            onProgress(total)
        }
    } catch (e: java.io.IOException) {
        return ChecksumOutcome.Failed("The file could not be read: ${e.message ?: e.javaClass.simpleName}", total)
    }
    return ChecksumOutcome.Done(total, digests.mapValues { toHex(it.value.digest()) })
}

/** Lowercase hex with spaces, colons, dashes and a leading "sha256:"-style prefix removed; null if nothing usable. */
fun normalizeChecksum(text: String): String? {
    var t = text.trim().lowercase(Locale.ROOT)
    val colon = t.indexOf(':')
    // A label such as "sha256:" or "md5:" has a non-hex letter; "ba:78:..." (colon-separated hex pairs) does not.
    if (colon in 1..8) {
        val prefix = t.substring(0, colon)
        val isLabel = prefix.all { it.isLetterOrDigit() || it == '-' } && prefix.any { it !in '0'..'9' && it !in 'a'..'f' }
        if (isLabel) t = t.substring(colon + 1)
    }
    // Download pages often print "<hash>  filename"; only the first token is the hash.
    t = t.trim().split(Regex("\\s+")).firstOrNull().orEmpty()
    t = t.replace(":", "").replace("-", "")
    return t.takeIf { it.isNotEmpty() }
}

/** The algorithm a hex string of this length belongs to, or null. */
fun algorithmForLength(hexLength: Int): ChecksumAlgo? = ChecksumAlgo.values().firstOrNull { it.hexLength == hexLength }

enum class ChecksumVerdict { MATCH, MISMATCH, INVALID_INPUT, NOT_ENTERED }

data class ChecksumComparison(
    val verdict: ChecksumVerdict,
    /** The algorithm the entered value was compared as, when it could be determined. */
    val algo: ChecksumAlgo? = null,
    val message: String,
)

/** Compares what the user typed with the calculated digests. Never reports MATCH on a guess. */
fun compareChecksum(expectedText: String, calculated: Map<ChecksumAlgo, String>): ChecksumComparison {
    if (expectedText.isBlank()) return ChecksumComparison(ChecksumVerdict.NOT_ENTERED, null, "Enter the checksum published for this file to compare.")
    val norm = normalizeChecksum(expectedText)
        ?: return ChecksumComparison(ChecksumVerdict.INVALID_INPUT, null, "The text contains no checksum.")
    if (!norm.all { it in '0'..'9' || it in 'a'..'f' }) {
        return ChecksumComparison(ChecksumVerdict.INVALID_INPUT, null, "A checksum uses only the digits 0-9 and the letters a-f.")
    }
    val algo = algorithmForLength(norm.length)
        ?: return ChecksumComparison(
            ChecksumVerdict.INVALID_INPUT, null,
            "A checksum of ${norm.length} characters is not SHA-256 (64), SHA-1 (40) or MD5 (32).",
        )
    val got = calculated[algo]
        ?: return ChecksumComparison(ChecksumVerdict.INVALID_INPUT, algo, "${algo.label} was not calculated for this file.")
    // Fixed-time comparison is unnecessary here (nothing secret), but equal lengths are guaranteed above.
    return if (got == norm) {
        ChecksumComparison(
            ChecksumVerdict.MATCH, algo,
            "The ${algo.label} of this file equals the value you entered." +
                if (algo.legacy) " ${algo.label} is a legacy checksum: it detects a damaged download, but it is not strong evidence against deliberate tampering." else "",
        )
    } else {
        ChecksumComparison(
            ChecksumVerdict.MISMATCH, algo,
            "The ${algo.label} of this file differs from the value you entered. The download is damaged or is not the file the checksum was published for. Do not use it.",
        )
    }
}
