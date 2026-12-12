package com.patronhubdevs.bootforge

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.ByteArrayInputStream
import java.io.IOException
import java.io.InputStream
import java.security.MessageDigest

class ChecksumsTest {
    private fun done(o: ChecksumOutcome) = o as ChecksumOutcome.Done

    @Test fun knownVectorsForAllThreeAlgorithms() {
        val abc = done(computeChecksums(ByteArrayInputStream("abc".toByteArray())))
        assertEquals("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad", abc.hex[ChecksumAlgo.SHA256])
        assertEquals("a9993e364706816aba3e25717850c26c9cd0d89d", abc.hex[ChecksumAlgo.SHA1])
        assertEquals("900150983cd24fb0d6963f7d28e17f72", abc.hex[ChecksumAlgo.MD5])
        assertEquals(3L, abc.bytes)
        val empty = done(computeChecksums(ByteArrayInputStream(ByteArray(0))))
        assertEquals("e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855", empty.hex[ChecksumAlgo.SHA256])
        assertEquals("da39a3ee5e6b4b0d3255bfef95601890afd80709", empty.hex[ChecksumAlgo.SHA1])
        assertEquals("d41d8cd98f00b204e9800998ecf8427e", empty.hex[ChecksumAlgo.MD5])
    }

    @Test fun onlyTheRequestedAlgorithmsAreComputed() {
        val r = done(computeChecksums(ByteArrayInputStream("abc".toByteArray()), setOf(ChecksumAlgo.SHA256)))
        assertEquals(setOf(ChecksumAlgo.SHA256), r.hex.keys)
    }

    @Test fun resultDoesNotDependOnTheReadChunkSize() {
        val data = ByteArray(1_000_003) { (it * 31 + 7).toByte() }
        val a = done(computeChecksums(ByteArrayInputStream(data), bufferBytes = 4096)).hex
        val b = done(computeChecksums(ByteArrayInputStream(data), bufferBytes = 1 shl 20)).hex
        assertEquals(a, b)
        assertEquals(toHexRef(MessageDigest.getInstance("SHA-256").digest(data)), a[ChecksumAlgo.SHA256])
    }

    /** A stream that produces [size] bytes on demand and holds none of them. */
    private class Generated(val size: Long, val failAt: Long = -1) : InputStream() {
        var produced = 0L
        var maxRequest = 0
        override fun read(): Int = error("single-byte reads are not expected")
        override fun read(b: ByteArray, off: Int, len: Int): Int {
            if (produced >= size) return -1
            if (failAt in 0..produced) throw IOException("simulated read error")
            maxRequest = maxOf(maxRequest, len)
            val n = minOf(len.toLong(), size - produced).toInt()
            for (i in 0 until n) b[off + i] = ((produced + i) * 13 + 5).toByte()
            produced += n
            return n
        }
    }

    @Test fun aLargeFileIsProcessedInChunksWithoutLoadingItWhole() {
        val size = 256L shl 20 // 256 MiB: far more than the 1 MiB working buffer
        val g = Generated(size)
        var lastProgress = 0L
        var calls = 0
        val r = done(computeChecksums(g, setOf(ChecksumAlgo.SHA256, ChecksumAlgo.MD5)) { p -> assertTrue(p > lastProgress); lastProgress = p; calls++ })
        assertEquals(size, r.bytes)
        assertEquals(size, lastProgress)
        assertTrue("reads asked for at most one buffer at a time", g.maxRequest <= CHECKSUM_BUFFER_BYTES)
        assertTrue(calls >= 256)
        // independent reference computed with a different chunk size
        val ref = MessageDigest.getInstance("SHA-256")
        val g2 = Generated(size); val buf = ByteArray(65536)
        while (true) { val n = g2.read(buf, 0, buf.size); if (n < 0) break; ref.update(buf, 0, n) }
        assertEquals(toHexRef(ref.digest()), r.hex[ChecksumAlgo.SHA256])
    }

    @Test fun cancellationStopsPartWayAndReturnsNoDigests() {
        val g = Generated(64L shl 20)
        var chunks = 0
        val r = computeChecksums(g, cancelled = { chunks++ >= 5 })
        assertTrue(r is ChecksumOutcome.Cancelled)
        assertTrue((r as ChecksumOutcome.Cancelled).bytesRead in 1 until (64L shl 20))
    }

    @Test fun aReadErrorIsReportedNotTurnedIntoADigest() {
        val r = computeChecksums(Generated(10L shl 20, failAt = 3L shl 20))
        assertTrue(r is ChecksumOutcome.Failed)
        assertTrue((r as ChecksumOutcome.Failed).message.contains("could not be read"))
        assertTrue(r.bytesRead >= 3L shl 20)
    }

    @Test fun noAlgorithmSelectedIsAnError() {
        assertTrue(computeChecksums(ByteArrayInputStream(ByteArray(1)), emptySet()) is ChecksumOutcome.Failed)
    }

    // ---- comparison

    private val abc = mapOf(
        ChecksumAlgo.SHA256 to "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
        ChecksumAlgo.SHA1 to "a9993e364706816aba3e25717850c26c9cd0d89d",
        ChecksumAlgo.MD5 to "900150983cd24fb0d6963f7d28e17f72",
    )

    @Test fun matchesWhateverTheCaseSpacingOrFormat() {
        val sha = abc[ChecksumAlgo.SHA256]!!
        for (text in listOf(sha, sha.uppercase(), " $sha\n", "sha256:$sha", "SHA256: ${sha.uppercase()}", "$sha  ubuntu.iso",
            sha.chunked(2).joinToString(":"), sha.chunked(8).joinToString(" ").replace(" ", "")))
            assertEquals(text, ChecksumVerdict.MATCH, compareChecksum(text, abc).verdict)
        assertEquals(ChecksumVerdict.MATCH, compareChecksum(abc[ChecksumAlgo.SHA1]!!, abc).verdict)
        assertEquals(ChecksumVerdict.MATCH, compareChecksum(abc[ChecksumAlgo.MD5]!!, abc).verdict)
    }

    @Test fun oneWrongCharacterIsAMismatchAndSaysDoNotUse() {
        val sha = abc[ChecksumAlgo.SHA256]!!
        val wrong = sha.dropLast(1) + (if (sha.last() == '0') '1' else '0')
        val c = compareChecksum(wrong, abc)
        assertEquals(ChecksumVerdict.MISMATCH, c.verdict)
        assertEquals(ChecksumAlgo.SHA256, c.algo)
        assertTrue(c.message.contains("Do not use it"))
    }

    @Test fun inputThatIsNotAChecksumIsNeverAMatchOrAMismatch() {
        assertEquals(ChecksumVerdict.NOT_ENTERED, compareChecksum("   ", abc).verdict)
        assertEquals(ChecksumVerdict.INVALID_INPUT, compareChecksum("hello world", abc).verdict)
        assertEquals(ChecksumVerdict.INVALID_INPUT, compareChecksum("abc123", abc).verdict)
        assertEquals(ChecksumVerdict.INVALID_INPUT, compareChecksum("g".repeat(64), abc).verdict)
        assertEquals(ChecksumVerdict.INVALID_INPUT, compareChecksum("a".repeat(65), abc).verdict)
        assertEquals(ChecksumVerdict.INVALID_INPUT, compareChecksum(abc[ChecksumAlgo.SHA256]!!, emptyMap()).verdict)
    }

    @Test fun legacyAlgorithmsAreLabelledAsWeak() {
        val md5 = compareChecksum(abc[ChecksumAlgo.MD5]!!, abc)
        assertTrue(md5.message.contains("legacy"))
        assertFalse(compareChecksum(abc[ChecksumAlgo.SHA256]!!, abc).message.contains("legacy"))
    }

    @Test fun normalizeHandlesPrefixesAndTrailingFileNames() {
        assertEquals("abcdef", normalizeChecksum("SHA256:AB:CD:EF"))
        assertEquals("abcdef", normalizeChecksum("abcdef *file.iso"))
        assertNull(normalizeChecksum("   "))
        assertEquals(ChecksumAlgo.SHA1, algorithmForLength(40))
        assertNull(algorithmForLength(41))
    }

    private fun toHexRef(b: ByteArray) = b.joinToString("") { "%02x".format(it) }
}
