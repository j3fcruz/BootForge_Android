package com.patronhubdevs.bootforge

/**
 * Platform side of the BOT transport, called back from Rust.
 *
 * bulkOut/bulkIn must complete the entire transfer (looping internally in
 * platform-sized chunks) and return the byte count, or one of the negative
 * codes below. bulkIn stops early when a short packet ends the transfer.
 */
interface UsbTransport {
    fun bulkOut(data: ByteArray, length: Int, timeoutMs: Int): Int
    fun bulkIn(buf: ByteArray, length: Int, timeoutMs: Int): Int
    fun clearHalt(endpointIn: Boolean): Boolean
    fun botReset(): Boolean

    /** Highest LUN index, or -1 when the device does not answer GET MAX LUN. */
    fun getMaxLun(): Int

    companion object {
        const val ERR_TIMEOUT = -1
        const val ERR_STALL = -2
        const val ERR_DISCONNECTED = -3
        const val ERR_OTHER = -4
    }
}

fun interface ProgressListener {
    /** phase: 0 preparing, 1 writing, 2 flushing, 3 verifying, 4 done. */
    fun onProgress(phase: Int, done: Long, total: Long)
}
