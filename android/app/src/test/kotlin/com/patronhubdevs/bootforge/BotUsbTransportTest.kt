package com.patronhubdevs.bootforge

import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** Scripted USB I/O; records calls and can fail on demand. */
class FakeUsbIo : UsbIo {
    var attached = true
    var clock = 0L
    val bulkOutCalls = mutableListOf<Triple<Int, Int, Int>>() // endpoint, offset, length
    val bulkInCalls = mutableListOf<Int>()
    val controls = mutableListOf<List<Int>>()
    val sent = java.io.ByteArrayOutputStream()
    var inQueue: ArrayDeque<ByteArray> = ArrayDeque()
    var failOutAtCall = -1
    var failInAtCall = -1
    var failAdvancesClockBy = 0L
    var maxOutPerCall = Int.MAX_VALUE
    var controlResult: (Int, Int) -> Int = { _, _ -> 0 }
    var maxLunByte: Byte = 0

    override fun bulkOut(endpointAddress: Int, buf: ByteArray, offset: Int, length: Int, timeoutMs: Int): Int {
        bulkOutCalls += Triple(endpointAddress, offset, length)
        if (failOutAtCall == bulkOutCalls.size - 1) { clock += failAdvancesClockBy; return -1 }
        val n = minOf(length, maxOutPerCall)
        sent.write(buf, offset, n)
        return n
    }

    override fun bulkIn(endpointAddress: Int, buf: ByteArray, offset: Int, length: Int, timeoutMs: Int): Int {
        bulkInCalls += length
        if (failInAtCall == bulkInCalls.size - 1) { clock += failAdvancesClockBy; return -1 }
        val next = inQueue.removeFirstOrNull() ?: return 0
        val n = minOf(next.size, length)
        System.arraycopy(next, 0, buf, offset, n)
        return n
    }

    override fun control(requestType: Int, request: Int, value: Int, index: Int, buf: ByteArray?, length: Int, timeoutMs: Int): Int {
        controls += listOf(requestType, request, value, index, length)
        if (request == 0xFE && buf != null && length == 1) { buf[0] = maxLunByte; return 1 }
        return controlResult(requestType, request)
    }

    override fun isAttached() = attached
}

class BotUsbTransportTest {
    private val inEp = 0x81
    private val outEp = 0x02
    private fun transport(io: FakeUsbIo) = BotUsbTransport(io, 0, inEp, outEp) { io.clock }

    @Test fun bulkOutChunksAt16KiBAndSendsEverything() {
        val io = FakeUsbIo()
        val data = ByteArray(40_000) { (it % 251).toByte() }
        assertEquals(40_000, transport(io).bulkOut(data, data.size, 5000))
        assertEquals(listOf(16384, 16384, 7232), io.bulkOutCalls.map { it.third })
        assertTrue(io.bulkOutCalls.all { it.first == outEp })
        assertArrayEquals(data, io.sent.toByteArray())
    }

    @Test fun bulkOutHandlesPartialChunkTransfers() {
        val io = FakeUsbIo().apply { maxOutPerCall = 4096 }
        val data = ByteArray(10_000) { it.toByte() }
        assertEquals(10_000, transport(io).bulkOut(data, data.size, 5000))
        assertArrayEquals(data, io.sent.toByteArray())
    }

    @Test fun bulkInFillsBufferAcrossChunks() {
        val io = FakeUsbIo()
        io.inQueue.add(ByteArray(16384) { 1 }); io.inQueue.add(ByteArray(16384) { 2 }); io.inQueue.add(ByteArray(3000) { 3 })
        val buf = ByteArray(35_768)
        assertEquals(35_768, transport(io).bulkIn(buf, buf.size, 5000))
        assertEquals(1, buf[0].toInt()); assertEquals(2, buf[16384].toInt()); assertEquals(3, buf[32768].toInt())
        assertTrue(io.bulkInCalls.all { it <= 16384 })
    }

    @Test fun shortPacketEndsInboundTransfer() {
        val io = FakeUsbIo()
        io.inQueue.add(ByteArray(36) { 7 })
        val buf = ByteArray(512)
        assertEquals(36, transport(io).bulkIn(buf, buf.size, 5000))
        assertEquals(1, io.bulkInCalls.size) // no further read after a short packet
    }

    @Test fun unplugIsReportedAsDisconnected() {
        val io = FakeUsbIo().apply { failOutAtCall = 0; attached = false }
        assertEquals(UsbTransport.ERR_DISCONNECTED, transport(io).bulkOut(ByteArray(512), 512, 5000))
        val io2 = FakeUsbIo().apply { failInAtCall = 0; attached = false }
        assertEquals(UsbTransport.ERR_DISCONNECTED, transport(io2).bulkIn(ByteArray(512), 512, 5000))
    }

    @Test fun failureAfterFullTimeoutIsTimeoutQuickFailureIsStall() {
        val slow = FakeUsbIo().apply { failInAtCall = 0; failAdvancesClockBy = 5000 }
        assertEquals(UsbTransport.ERR_TIMEOUT, transport(slow).bulkIn(ByteArray(512), 512, 5000))
        val quick = FakeUsbIo().apply { failInAtCall = 0; failAdvancesClockBy = 3 }
        assertEquals(UsbTransport.ERR_STALL, transport(quick).bulkIn(ByteArray(512), 512, 5000))
    }

    @Test fun midTransferFailureStopsAndReportsError() {
        val io = FakeUsbIo().apply { failOutAtCall = 1; failAdvancesClockBy = 1 }
        assertEquals(UsbTransport.ERR_STALL, transport(io).bulkOut(ByteArray(40_000), 40_000, 5000))
        assertEquals(2, io.bulkOutCalls.size)
    }

    @Test fun rejectsLengthsLargerThanBuffer() {
        val io = FakeUsbIo()
        assertEquals(UsbTransport.ERR_OTHER, transport(io).bulkOut(ByteArray(10), 11, 100))
        assertEquals(UsbTransport.ERR_OTHER, transport(io).bulkIn(ByteArray(10), 11, 100))
        assertTrue(io.bulkOutCalls.isEmpty() && io.bulkInCalls.isEmpty())
    }

    @Test fun clearHaltTargetsTheRightEndpoint() {
        val io = FakeUsbIo()
        val t = transport(io)
        assertTrue(t.clearHalt(true)); assertTrue(t.clearHalt(false))
        // requestType 0x02 (standard, endpoint), CLEAR_FEATURE(1), ENDPOINT_HALT(0), index = endpoint address
        assertEquals(listOf(0x02, 0x01, 0, inEp, 0), io.controls[0])
        assertEquals(listOf(0x02, 0x01, 0, outEp, 0), io.controls[1])
        io.controlResult = { _, _ -> -1 }
        assertFalse(t.clearHalt(true))
    }

    @Test fun botResetIsClassRequest0xFFOnTheInterface() {
        val io = FakeUsbIo()
        val t = BotUsbTransport(io, 3, inEp, outEp) { io.clock }
        assertTrue(t.botReset())
        assertEquals(listOf(0x21, 0xFF, 0, 3, 0), io.controls[0])
    }

    @Test fun getMaxLunParsesOneByteAnswerOrReportsUnsupported() {
        val io = FakeUsbIo().apply { maxLunByte = 2 }
        val t = transport(io)
        assertEquals(2, t.getMaxLun())
        assertEquals(listOf(0xA1, 0xFE, 0, 0, 1), io.controls[0])
        io.controlResult = { _, _ -> -1 }
        val stalled = object : UsbIo by io { override fun control(requestType: Int, request: Int, value: Int, index: Int, buf: ByteArray?, length: Int, timeoutMs: Int) = -1 }
        assertEquals(-1, BotUsbTransport(stalled, 0, inEp, outEp).getMaxLun())
    }

    @Test fun requestJsonEscapesUserTextAndRoundTrips() {
        val j = buildWriteRequest("fp|1\"x", "ERASE usb:1-2", "my \"disk\".img", 4096L, "RawWrite", true, 1 shl 20, 262144)
        val o = org.json.JSONObject(j)
        assertEquals("fp|1\"x", o.getString("expected_fingerprint"))
        assertEquals("my \"disk\".img", o.getString("image_name"))
        assertEquals(262144L, o.getLong("max_transfer_bytes"))
        assertEquals(4096L, o.getLong("expected_image_size"))
        assertEquals("RawWrite", o.getString("method"))
    }

    @Test fun parsesEngineResultsAndErrors() {
        val ok = """{"ok":true,"identity":{"path":"usb:1","vendor":"ACME","model":"Stick","serial":null,"vendor_id":4660,"product_id":43981,
            "capacity_bytes":8388608,"logical_block_size":512,"connection":"usb","removable":true},
            "fingerprint":"fp","confirmation_phrase":"ERASE usb:1","eligible":false,"ineligible_reason":"no serial","sync_cache_supported":false,"log":["a","b"]}"""
        val p = (parseDeviceProbe(ok) as EngineResult.Ok).value
        assertEquals(8388608L, p.capacityBytes); assertEquals(null, p.serial); assertFalse(p.syncCacheSupported); assertEquals(2, p.log.size)
        assertFalse(p.eligible); assertEquals("no serial", p.ineligibleReason)
        val bad = """{"ok":false,"error":{"class":"Device:Disconnected","message":"gone","recovery":"replug","bytes_written":4096,"target_modified":true}}"""
        val e = (parseDeviceProbe(bad) as EngineResult.Err).error
        assertEquals("Device:Disconnected", e.cls); assertTrue(e.targetModified); assertEquals(4096L, e.bytesWritten)
        val w = """{"ok":true,"image_bytes":10,"sha256":"ab","verified":true,"verification_performed":true,"seconds":1.5,"mib_per_s":2.0,
            "buffer_bytes":1048576,"boot_tested":false,"log":[]}"""
        val out = (parseWriteOutcome(w) as EngineResult.Ok).value
        assertTrue(out.verified && !out.bootTested)
    }
}
