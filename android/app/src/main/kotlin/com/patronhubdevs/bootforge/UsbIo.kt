package com.patronhubdevs.bootforge

/**
 * The minimal USB I/O surface BotUsbTransport needs. Production code adapts
 * UsbDeviceConnection to this (AndroidUsbIo); tests supply a scripted fake.
 */
interface UsbIo {
    /** Returns bytes transferred or a negative value on failure/timeout (Android semantics). */
    fun bulkOut(endpointAddress: Int, buf: ByteArray, offset: Int, length: Int, timeoutMs: Int): Int
    fun bulkIn(endpointAddress: Int, buf: ByteArray, offset: Int, length: Int, timeoutMs: Int): Int

    /** Control transfer on endpoint 0; returns bytes transferred or negative on failure. */
    fun control(requestType: Int, request: Int, value: Int, index: Int, buf: ByteArray?, length: Int, timeoutMs: Int): Int

    /** False once the device has been unplugged. */
    fun isAttached(): Boolean
}
