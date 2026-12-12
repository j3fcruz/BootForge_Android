package com.patronhubdevs.bootforge

import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.hardware.usb.UsbConstants
import android.hardware.usb.UsbDevice
import android.hardware.usb.UsbDeviceConnection
import android.hardware.usb.UsbEndpoint
import android.hardware.usb.UsbInterface
import android.hardware.usb.UsbManager
import android.os.Build

/**
 * USB Host discovery, permission and connection handling. Only devices the USB
 * host stack exposes are ever visible, so the phone's internal storage can
 * never be selected as a target.
 */
object UsbHost {
    const val ACTION_PERMISSION = "com.patronhubdevs.bootforge.USB_PERMISSION"

    private const val SUBCLASS_SCSI = 6
    private const val PROTOCOL_BOT = 0x50
    private const val PROTOCOL_UAS = 0x62

    class MassStorage(
        val device: UsbDevice,
        val iface: UsbInterface,
        val inEp: UsbEndpoint,
        val outEp: UsbEndpoint,
    )

    sealed class Support {
        abstract val device: UsbDevice
        class Supported(val storage: MassStorage) : Support() {
            override val device: UsbDevice get() = storage.device
        }
        class Unsupported(override val device: UsbDevice, val reason: String) : Support()
    }

    private fun interfaces(d: UsbDevice): List<UsbInterface> = (0 until d.interfaceCount).map { d.getInterface(it) }

    private fun bulkEndpoints(i: UsbInterface): Pair<UsbEndpoint, UsbEndpoint>? {
        var inEp: UsbEndpoint? = null
        var outEp: UsbEndpoint? = null
        for (e in (0 until i.endpointCount).map { i.getEndpoint(it) }) {
            if (e.type != UsbConstants.USB_ENDPOINT_XFER_BULK) continue
            if (e.direction == UsbConstants.USB_DIR_IN && inEp == null) inEp = e
            if (e.direction == UsbConstants.USB_DIR_OUT && outEp == null) outEp = e
        }
        return if (inEp != null && outEp != null) inEp to outEp else null
    }

    /** Classify one attached USB device. BOT is supported; UAS-only is explicitly not. */
    fun classify(d: UsbDevice): Support {
        val storage = interfaces(d).filter { it.interfaceClass == UsbConstants.USB_CLASS_MASS_STORAGE }
        if (storage.isEmpty()) return Support.Unsupported(d, "not a USB mass-storage device")
        val bot = storage.firstOrNull { it.interfaceSubclass == SUBCLASS_SCSI && it.interfaceProtocol == PROTOCOL_BOT }
        if (bot != null) {
            val eps = bulkEndpoints(bot) ?: return Support.Unsupported(d, "BOT interface lacks bulk IN/OUT endpoints")
            return Support.Supported(MassStorage(d, bot, eps.first, eps.second))
        }
        return if (storage.any { it.interfaceProtocol == PROTOCOL_UAS }) {
            Support.Unsupported(d, "USB Attached SCSI (UAS) only; no Bulk-Only alternate setting offered. UAS is not implemented")
        } else {
            Support.Unsupported(d, "mass-storage device without a SCSI Bulk-Only interface")
        }
    }

    fun scan(manager: UsbManager): List<Support> = manager.deviceList.values.sortedBy { it.deviceName }.map(::classify)

    fun hasPermission(manager: UsbManager, d: UsbDevice): Boolean = manager.hasPermission(d)

    /** Result arrives as a broadcast with [ACTION_PERMISSION] (EXTRA_PERMISSION_GRANTED). */
    fun requestPermission(context: Context, manager: UsbManager, d: UsbDevice) {
        val intent = Intent(ACTION_PERMISSION).setPackage(context.packageName)
        // The system adds extras to this intent, so it must be mutable (API 31+ requires an explicit flag).
        val flags = if (Build.VERSION.SDK_INT >= 31) PendingIntent.FLAG_MUTABLE else 0
        manager.requestPermission(d, PendingIntent.getBroadcast(context, 0, intent, flags))
    }

    class OpenFailure(message: String) : Exception(message)

    class Opened(val connection: UsbDeviceConnection, val storage: MassStorage, private val manager: UsbManager) :
        AutoCloseable {
        fun transport(): BotUsbTransport = BotUsbTransport(
            AndroidUsbIo(connection, storage.device, manager, listOf(storage.inEp, storage.outEp)),
            storage.iface.id,
            storage.inEp.address,
            storage.outEp.address,
        )

        override fun close() {
            runCatching { connection.releaseInterface(storage.iface) }
            runCatching { connection.close() }
        }
    }

    @Throws(OpenFailure::class)
    fun open(manager: UsbManager, storage: MassStorage): Opened {
        if (!manager.hasPermission(storage.device)) throw OpenFailure("USB permission not granted for this device")
        val conn = manager.openDevice(storage.device) ?: throw OpenFailure("the system refused to open the USB device")
        if (!conn.claimInterface(storage.iface, true)) {
            conn.close()
            throw OpenFailure("could not claim the mass-storage interface (in use by another app?)")
        }
        // Select the BOT alternate setting for devices that also offer UAS.
        if (storage.iface.alternateSetting != 0 && !conn.setInterface(storage.iface)) {
            conn.releaseInterface(storage.iface)
            conn.close()
            throw OpenFailure("could not select the Bulk-Only alternate setting")
        }
        return Opened(conn, storage, manager)
    }

    fun deviceInfoJson(storage: MassStorage): String {
        val d = storage.device
        val serial = try {
            d.serialNumber
        } catch (_: SecurityException) {
            null
        }
        return buildDeviceInfo(d.deviceName, d.vendorId, d.productId, serial)
    }
}
