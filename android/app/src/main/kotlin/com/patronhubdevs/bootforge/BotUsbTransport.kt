package com.patronhubdevs.bootforge

/**
 * USB Mass Storage Bulk-Only transport primitives on top of [UsbIo].
 *
 * UsbDeviceConnection.bulkTransfer cannot report *why* a transfer failed and
 * historically limits a single call to 16 KiB, so this class (a) chunks, and
 * (b) classifies failures: unplug → DISCONNECTED; failure after the full timeout →
 * TIMEOUT; quick failure → STALL (the BOT layer in Rust treats stall and
 * unknown errors with the same clear-halt / reset-recovery sequence).
 */
class BotUsbTransport(
    private val io: UsbIo,
    private val interfaceNumber: Int,
    private val inEndpoint: Int,
    private val outEndpoint: Int,
    private val nowMs: () -> Long = { System.nanoTime() / 1_000_000 },
) : UsbTransport {

    companion object {
        const val CHUNK = 16 * 1024
        const val CONTROL_TIMEOUT_MS = 5_000
        const val REQ_BOT_RESET = 0xFF
        const val REQ_GET_MAX_LUN = 0xFE
        const val REQ_CLEAR_FEATURE = 0x01
        const val FEATURE_ENDPOINT_HALT = 0
        const val TYPE_CLASS_INTERFACE_OUT = 0x21
        const val TYPE_CLASS_INTERFACE_IN = 0xA1
        const val TYPE_STANDARD_ENDPOINT_OUT = 0x02
    }

    private fun classify(startedMs: Long, timeoutMs: Int): Int = when {
        !io.isAttached() -> UsbTransport.ERR_DISCONNECTED
        nowMs() - startedMs >= timeoutMs -> UsbTransport.ERR_TIMEOUT
        else -> UsbTransport.ERR_STALL
    }

    override fun bulkOut(data: ByteArray, length: Int, timeoutMs: Int): Int {
        if (length < 0 || length > data.size) return UsbTransport.ERR_OTHER
        val started = nowMs()
        var off = 0
        while (off < length) {
            val remaining = (timeoutMs - (nowMs() - started)).toInt().coerceAtLeast(1)
            val n = minOf(CHUNK, length - off)
            val r = io.bulkOut(outEndpoint, data, off, n, remaining)
            if (r < 0) return classify(started, timeoutMs)
            if (r == 0) return if (io.isAttached()) UsbTransport.ERR_OTHER else UsbTransport.ERR_DISCONNECTED
            off += r
        }
        return off
    }

    override fun bulkIn(buf: ByteArray, length: Int, timeoutMs: Int): Int {
        if (length < 0 || length > buf.size) return UsbTransport.ERR_OTHER
        val started = nowMs()
        var off = 0
        while (off < length) {
            val remaining = (timeoutMs - (nowMs() - started)).toInt().coerceAtLeast(1)
            val n = minOf(CHUNK, length - off)
            val r = io.bulkIn(inEndpoint, buf, off, n, remaining)
            if (r < 0) return classify(started, timeoutMs)
            off += r
            if (r < n) break // short packet (or zero-length packet) terminates the transfer
        }
        return off
    }

    override fun clearHalt(endpointIn: Boolean): Boolean {
        val ep = if (endpointIn) inEndpoint else outEndpoint
        return io.control(
            TYPE_STANDARD_ENDPOINT_OUT, REQ_CLEAR_FEATURE, FEATURE_ENDPOINT_HALT, ep, null, 0, CONTROL_TIMEOUT_MS,
        ) >= 0
    }

    override fun botReset(): Boolean =
        io.control(TYPE_CLASS_INTERFACE_OUT, REQ_BOT_RESET, 0, interfaceNumber, null, 0, CONTROL_TIMEOUT_MS) >= 0

    override fun getMaxLun(): Int {
        val b = ByteArray(1)
        val r = io.control(TYPE_CLASS_INTERFACE_IN, REQ_GET_MAX_LUN, 0, interfaceNumber, b, 1, CONTROL_TIMEOUT_MS)
        return if (r == 1) b[0].toInt() and 0xFF else -1
    }
}
