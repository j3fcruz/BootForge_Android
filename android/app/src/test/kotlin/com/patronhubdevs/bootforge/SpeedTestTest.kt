package com.patronhubdevs.bootforge

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

private class FakeTarget(var free: Long? = null, val failWriteAt: Long = -1, val failMessage: String = "boom", val deleteWorks: Boolean = true) : SpeedTarget {
    var created = 0
    var deleted = false
    var synced = 0
    var closed = 0
    var bytes = 0L
    var onWrite: () -> Unit = {}
    override fun freeBytes() = free
    override fun create(): SpeedSink {
        created++
        return object : SpeedSink {
            override fun write(buf: ByteArray, off: Int, len: Int) {
                onWrite()
                if (failWriteAt in 0..bytes) throw java.io.IOException(failMessage)
                bytes += len
            }
            override fun sync() { synced++ }
            override fun close() { closed++ }
        }
    }
    override fun delete(): Boolean { if (deleteWorks) deleted = true; return deleteWorks }
}

class SpeedTestTest {
    private val MiB = 1L shl 20

    @Test fun measuresMiBPerSecondFromTheClockAndSyncsBeforeStopping() {
        val t = FakeTarget()
        var now = 0L
        t.onWrite = { now += 100_000_000L } // each 1 MiB takes 0.1 s => 10 MiB/s
        val o = runWriteSpeedTest(t, 20 * MiB, nanoTime = { now }) as SpeedOutcome.Done
        assertEquals(20 * MiB, o.bytes)
        assertEquals(10.0, o.mibPerSecond, 0.01)
        assertEquals(10.0, o.slowestMibPerSecond, 0.5)
        assertEquals("exactly one test file is created", 1, t.created)
        assertEquals("data is flushed to the drive before the clock stops", 1, t.synced)
        assertTrue(t.deleted && o.fileRemoved)
        assertEquals(1, t.closed)
        assertTrue(speedOutcomeText(o).contains("was removed"))
    }

    @Test fun aStallShowsInTheSlowestWindow() {
        val t = FakeTarget()
        var now = 0L; var i = 0
        t.onWrite = { now += if (i++ == 5) 3_000_000_000L else 50_000_000L }
        val o = runWriteSpeedTest(t, 30 * MiB, nanoTime = { now }) as SpeedOutcome.Done
        assertTrue("slowest ${o.slowestMibPerSecond} should be far below the average ${o.mibPerSecond}", o.slowestMibPerSecond < o.mibPerSecond / 2)
    }

    @Test fun cancellationStopsPartWayAndRemovesTheFile() {
        val t = FakeTarget()
        var calls = 0
        val o = runWriteSpeedTest(t, 100 * MiB, cancelled = { calls++ >= 7 })
        assertTrue(o is SpeedOutcome.Cancelled)
        o as SpeedOutcome.Cancelled
        assertEquals(7 * MiB, o.bytesWritten)
        assertTrue(o.fileRemoved && t.deleted)
        assertEquals(0, t.synced)
        assertEquals(1, t.closed)
    }

    @Test fun notEnoughSpaceCreatesNothing() {
        val t = FakeTarget(free = 50 * MiB)
        val o = runWriteSpeedTest(t, 100 * MiB)
        assertTrue(o is SpeedOutcome.NotEnoughSpace)
        assertEquals("no file is created when the space is insufficient", 0, t.created)
        assertEquals(0L, t.bytes)
        assertTrue(speedOutcomeText(o).contains("Nothing was written"))
    }

    @Test fun spaceNeededIncludesAMargin() {
        assertTrue(speedTestSpaceNeeded(100 * MiB) > 100 * MiB)
        assertTrue(speedTestSpaceNeeded(1 * MiB) >= 1 * MiB + 4 * MiB)
        // exactly the test size is not enough
        assertTrue(runWriteSpeedTest(FakeTarget(free = 100 * MiB), 100 * MiB) is SpeedOutcome.NotEnoughSpace)
        assertTrue(runWriteSpeedTest(FakeTarget(free = speedTestSpaceNeeded(10 * MiB)), 10 * MiB) is SpeedOutcome.Done)
    }

    @Test fun unknownFreeSpaceDoesNotBlockTheTest() {
        assertTrue(runWriteSpeedTest(FakeTarget(free = null), 4 * MiB) is SpeedOutcome.Done)
    }

    @Test fun aWriteErrorIsReportedAndTheFileIsRemoved() {
        val t = FakeTarget(failWriteAt = 5 * MiB)
        val o = runWriteSpeedTest(t, 20 * MiB) as SpeedOutcome.Failed
        assertTrue(o.message.contains("boom"))
        assertEquals(5 * MiB, o.bytesWritten)
        assertTrue(o.fileRemoved && t.deleted)
        assertEquals(1, t.closed)
    }

    @Test fun aFullDriveGetsAPlainMessage() {
        val t = FakeTarget(failWriteAt = 2 * MiB, failMessage = "write failed: ENOSPC (No space left on device)")
        val o = runWriteSpeedTest(t, 20 * MiB) as SpeedOutcome.Failed
        assertTrue(o.message.contains("ran out of free space"))
    }

    @Test fun ifTheFileCannotBeRemovedThePersonIsToldWhichFile() {
        val t = FakeTarget(deleteWorks = false)
        val o = runWriteSpeedTest(t, 3 * MiB) as SpeedOutcome.Done
        assertFalse(o.fileRemoved)
        assertTrue(speedOutcomeText(o).contains("bootforge-speedtest"))
        val c = runWriteSpeedTest(FakeTarget(deleteWorks = false), 50 * MiB, cancelled = { true }) as SpeedOutcome.Cancelled
        assertFalse(c.fileRemoved)
        assertTrue(speedOutcomeText(c).contains("delete"))
    }

    @Test fun aZeroSizedTestIsRefused() {
        val t = FakeTarget()
        assertTrue(runWriteSpeedTest(t, 0) is SpeedOutcome.Failed)
        assertEquals(0, t.created)
    }

    @Test fun progressNeverExceedsTheTotalAndEndsAtIt() {
        val t = FakeTarget(); var last = 0L
        runWriteSpeedTest(t, 5 * MiB + 123, onProgress = { d, total -> assertTrue(d <= total); last = d })
        assertEquals(5 * MiB + 123, last)
        assertEquals(5 * MiB + 123, t.bytes)
    }
}
