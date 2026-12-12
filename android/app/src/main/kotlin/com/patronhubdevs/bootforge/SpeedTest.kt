package com.patronhubdevs.bootforge

/**
 * Write-speed test that uses ONE new temporary file in a folder the person picked. It never opens, replaces
 * or appends to an existing file, never touches a partition table, and always tries to delete its file.
 *
 * What it measures: how fast data can be written into a file and flushed to the drive through Android's
 * file system. That is the figure people mean by "write speed", but it includes the file system, so it is
 * lower than the drive's raw speed and varies with free space and fragmentation.
 *
 * The storage is abstracted so the logic runs, and is tested, on a plain JVM.
 */
interface SpeedSink {
    fun write(buf: ByteArray, off: Int, len: Int)

    /** Forces written data to the drive. Without this the figure would measure memory, not the drive. */
    fun sync()
    fun close()
}

interface SpeedTarget {
    /** Free bytes on the volume, or null when unknown. */
    fun freeBytes(): Long?

    /** Creates a NEW empty test file. Must not reuse or truncate an existing file. */
    fun create(): SpeedSink

    /** Deletes the test file, if one was created (also called after a refusal for lack of space). True if it is gone. */
    fun delete(): Boolean
}

sealed class SpeedOutcome {
    data class Done(
        val bytes: Long,
        val seconds: Double,
        val mibPerSecond: Double,
        /** Slowest chunk-window, so a drive that stalls shows it. */
        val slowestMibPerSecond: Double,
        val fileRemoved: Boolean,
    ) : SpeedOutcome()

    data class Cancelled(val bytesWritten: Long, val fileRemoved: Boolean) : SpeedOutcome()
    data class NotEnoughSpace(val freeBytes: Long, val neededBytes: Long) : SpeedOutcome()
    data class Failed(val message: String, val bytesWritten: Long, val fileRemoved: Boolean) : SpeedOutcome()
}

const val SPEED_CHUNK_BYTES = 1 shl 20

/** Space required beyond the test size, for file system overhead. */
fun speedTestSpaceNeeded(testBytes: Long): Long = testBytes + maxOf(testBytes / 20, 4L shl 20)

fun runWriteSpeedTest(
    target: SpeedTarget,
    testBytes: Long,
    chunkBytes: Int = SPEED_CHUNK_BYTES,
    cancelled: () -> Boolean = { false },
    onProgress: (done: Long, total: Long) -> Unit = { _, _ -> },
    nanoTime: () -> Long = System::nanoTime,
): SpeedOutcome {
    if (testBytes <= 0) return SpeedOutcome.Failed("The test size must be larger than zero.", 0, true)
    val free = target.freeBytes()
    val needed = speedTestSpaceNeeded(testBytes)
    if (free != null && free < needed) {
        // Asking a real volume for its free space may already have created the (empty) test file.
        runCatching { target.delete() }
        return SpeedOutcome.NotEnoughSpace(free, needed)
    }

    // Incompressible-looking data, so a controller that compresses cannot flatter the result.
    val block = ByteArray(chunkBytes)
    var x = 0x9E3779B97F4A7C15uL.toLong()
    for (i in block.indices step 8) {
        x = x xor (x shl 13); x = x xor (x ushr 7); x = x xor (x shl 17)
        for (k in 0 until minOf(8, block.size - i)) block[i + k] = (x ushr (8 * k)).toByte()
    }

    var sink: SpeedSink? = null
    var written = 0L
    try {
        sink = target.create()
        val start = nanoTime()
        var winStart = start
        var winBytes = 0L
        var slowest = Double.MAX_VALUE
        while (written < testBytes) {
            if (cancelled()) {
                runCatching { sink.close() }
                return SpeedOutcome.Cancelled(written, target.delete())
            }
            val n = minOf(chunkBytes.toLong(), testBytes - written).toInt()
            block[0] = written.toByte() // make consecutive chunks differ
            sink.write(block, 0, n)
            written += n
            winBytes += n
            val now = nanoTime()
            if (now - winStart >= 1_000_000_000L) {
                slowest = minOf(slowest, winBytes / 1048576.0 / ((now - winStart) / 1e9))
                winStart = now; winBytes = 0
            }
            onProgress(written, testBytes)
        }
        sink.sync()
        val seconds = (nanoTime() - start) / 1e9
        sink.close()
        val removed = target.delete()
        val mib = written / 1048576.0 / maxOf(seconds, 1e-9)
        return SpeedOutcome.Done(written, seconds, mib, if (slowest == Double.MAX_VALUE) mib else slowest, removed)
    } catch (t: Throwable) {
        runCatching { sink?.close() }
        val removed = runCatching { target.delete() }.getOrDefault(false)
        val msg = t.message ?: t.javaClass.simpleName
        return SpeedOutcome.Failed(
            if (msg.contains("ENOSPC", true) || msg.contains("No space", true)) "The drive ran out of free space during the test." else msg,
            written, removed,
        )
    }
}

fun speedOutcomeText(o: SpeedOutcome): String = when (o) {
    is SpeedOutcome.Done -> String.format(java.util.Locale.US, "Write speed %.1f MB/s (%.1f MiB/s) for %s.", o.mibPerSecond * 1.048576, o.mibPerSecond, formatSize(o.bytes)) +
        if (!o.fileRemoved) " The test file could not be removed; delete \"bootforge-speedtest\" from the drive yourself." else " The test file was removed."
    is SpeedOutcome.Cancelled -> "Cancelled after ${formatSize(o.bytesWritten)}." + if (o.fileRemoved) " The test file was removed." else " The test file could not be removed; delete \"bootforge-speedtest\" from the drive yourself."
    is SpeedOutcome.NotEnoughSpace -> "The drive has ${formatSize(o.freeBytes)} free; this test needs ${formatSize(o.neededBytes)}. Nothing was written. Choose a smaller test or free some space."
    is SpeedOutcome.Failed -> "The test stopped: ${o.message}." + if (o.fileRemoved) " The test file was removed." else " The test file may still be on the drive; delete \"bootforge-speedtest\" yourself."
}
