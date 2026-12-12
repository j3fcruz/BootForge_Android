package com.patronhubdevs.bootforge

import android.hardware.usb.UsbDevice
import android.hardware.usb.UsbDeviceConnection
import android.hardware.usb.UsbEndpoint
import android.hardware.usb.UsbManager

/** Adapts an open UsbDeviceConnection to [UsbIo]. */
class AndroidUsbIo(
    private val connection: UsbDeviceConnection,
    private val device: UsbDevice,
    private val manager: UsbManager,
    endpoints: List<UsbEndpoint>,
) : UsbIo {
    private val byAddress: Map<Int, UsbEndpoint> = endpoints.associateBy { it.address }

    override fun bulkOut(endpointAddress: Int, buf: ByteArray, offset: Int, length: Int, timeoutMs: Int): Int {
        val ep = byAddress[endpointAddress] ?: return -1
        return connection.bulkTransfer(ep, buf, offset, length, timeoutMs)
    }

    override fun bulkIn(endpointAddress: Int, buf: ByteArray, offset: Int, length: Int, timeoutMs: Int): Int {
        val ep = byAddress[endpointAddress] ?: return -1
        return connection.bulkTransfer(ep, buf, offset, length, timeoutMs)
    }

    override fun control(
        requestType: Int, request: Int, value: Int, index: Int, buf: ByteArray?, length: Int, timeoutMs: Int,
    ): Int = connection.controlTransfer(requestType, request, value, index, buf, length, timeoutMs)

    override fun isAttached(): Boolean = manager.deviceList.containsKey(device.deviceName)
}
