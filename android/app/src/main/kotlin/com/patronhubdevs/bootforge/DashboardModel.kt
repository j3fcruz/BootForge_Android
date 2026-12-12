package com.patronhubdevs.bootforge

import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale
import java.util.TimeZone

/**
 * Everything the dashboard shows is derived here from application state. There is no sample data: an absent
 * value stays absent and the card says so. Pure, so the wording and the "never invent anything" rule are tested.
 */
data class DashboardInput(
    val engineError: String?,
    val usbDeviceCount: Int,
    val usbSupportedCount: Int,
    val driveSelected: Boolean,
    val driveLabel: String?,
    val drive: DriveFacts?,
    val imageName: String?,
    val image: ImageFacts?,
    val op: OperationState,
    /** Result of the Boot Media Verifier in this session; null if it has not run. */
    val mediaCheck: BootMediaCheck?,
)

data class DriveFacts(
    val vendorModel: String,
    val capacityBytes: Long,
    val connection: String,
    val usbId: String,
    val eligible: Boolean,
    val ineligibleReason: String?,
)

data class ImageFacts(
    val sizeBytes: Long,
    val compatibility: String,
    val mediaClass: String?,
    val family: String?,
    val confidence: String?,
    val profile: String?,
    val writable: Boolean,
)

data class StatusLine(val text: String, val level: FindingLevel)
data class FactRow(val label: String, val value: String, val level: FindingLevel = FindingLevel.INFO)

data class DashboardCard(val title: String, val status: StatusLine?, val rows: List<FactRow>, val note: String? = null)

data class DashboardModel(
    val usb: DashboardCard,
    val device: DashboardCard,
    val iso: DashboardCard,
    val lastOperation: DashboardCard,
    val verification: DashboardCard,
    val readiness: String?,
    val canWrite: Boolean,
    val canViewReport: Boolean,
)

fun compatibilityText(level: String): String = when (level) {
    "SUPPORTED" -> "SUPPORTED"
    "SUPPORTED_WITH_LIMITATIONS" -> "SUPPORTED WITH LIMITATIONS"
    "UNSUPPORTED" -> "UNSUPPORTED"
    "INVALID_IMAGE" -> "INVALID IMAGE"
    else -> "UNKNOWN"
}

fun compatibilityLevel(level: String): FindingLevel = when (level) {
    "SUPPORTED" -> FindingLevel.OK
    "SUPPORTED_WITH_LIMITATIONS", "UNKNOWN" -> FindingLevel.WARNING
    else -> FindingLevel.ERROR
}

fun formatTimestamp(ms: Long, zone: TimeZone = TimeZone.getDefault()): String =
    SimpleDateFormat("yyyy-MM-dd HH:mm", Locale.US).apply { timeZone = zone }.format(Date(ms))

private fun usbCard(i: DashboardInput): DashboardCard {
    val status = when {
        i.usbDeviceCount == 0 -> StatusLine("No USB device connected", FindingLevel.INFO)
        i.usbSupportedCount == 0 -> StatusLine("USB device connected, not supported", FindingLevel.WARNING)
        else -> StatusLine("USB drive connected", FindingLevel.OK)
    }
    val rows = if (i.usbDeviceCount == 0) emptyList() else listOf(
        FactRow("USB devices seen", i.usbDeviceCount.toString()),
        FactRow("Usable storage drives", i.usbSupportedCount.toString()),
    )
    val note = when {
        i.usbDeviceCount == 0 -> "Connect a drive through a USB OTG adapter."
        i.usbSupportedCount < i.usbDeviceCount -> "Only USB Mass Storage (Bulk-Only) drives can be used."
        else -> null
    }
    return DashboardCard("USB connection", status, rows, note)
}

private fun deviceCard(i: DashboardInput): DashboardCard {
    val d = i.drive
    return when {
        d != null -> DashboardCard(
            "Selected USB drive",
            if (d.eligible) StatusLine("ELIGIBLE", FindingLevel.OK) else StatusLine("NOT ELIGIBLE", FindingLevel.ERROR),
            listOf(
                FactRow("Device", d.vendorModel.ifBlank { "unknown" }),
                FactRow("Reported capacity", formatSize(d.capacityBytes)),
                FactRow("Connection", d.connection.uppercase()),
                FactRow("USB ID", d.usbId),
            ),
            note = if (d.eligible) "Capacity is what the drive reports; use the capacity check to test it." else d.ineligibleReason,
        )
        i.driveSelected -> DashboardCard(
            "Selected USB drive", StatusLine("NOT CHECKED", FindingLevel.WARNING),
            listOf(FactRow("Device", i.driveLabel ?: "unknown")),
            note = "Grant USB permission to read the drive's details.",
        )
        else -> DashboardCard("Selected USB drive", null, emptyList(), note = "No drive selected.")
    }
}

private fun isoCard(i: DashboardInput): DashboardCard {
    val a = i.image
    val name = i.imageName
    if (name == null) return DashboardCard("Selected ISO", null, emptyList(), note = "No image selected.")
    if (a == null) return DashboardCard("Selected ISO", null, listOf(FactRow("File", name)), note = "Not analysed yet, or the image could not be read.")
    val type = a.mediaClass?.let { mediaClassLabel(it) + (a.family?.let { f -> " ($f)" } ?: "") } ?: a.profile ?: "not identified"
    return DashboardCard(
        "Selected ISO",
        StatusLine(compatibilityText(a.compatibility), compatibilityLevel(a.compatibility)),
        listOf(
            FactRow("File", name),
            FactRow("Size", formatSize(a.sizeBytes)),
            FactRow("Detected type", type),
            FactRow("Confidence", a.confidence?.let { confidenceLabel(it) } ?: "not rated"),
            FactRow("BootForge can write it", if (a.writable) "yes" else "no", if (a.writable) FindingLevel.OK else FindingLevel.WARNING),
        ),
        note = "Detection reads the image structure. It does not prove the drive will boot.",
    )
}

private fun opCard(o: OperationState): DashboardCard {
    if (o.status == OpStatus.IDLE) {
        return DashboardCard(
            "Last operation", null, emptyList(),
            note = "No operation is recorded on this device. BootForge keeps only the most recent one.",
        )
    }
    val what = if (o.kind == OpKind.CAPACITY_TEST) "Capacity test" else "Image write"
    val level = when (o.status) {
        OpStatus.SUCCEEDED -> if (o.kind == OpKind.WRITE && o.verifiedLabel != "VERIFIED") FindingLevel.WARNING else FindingLevel.OK
        OpStatus.RUNNING -> FindingLevel.INFO
        else -> FindingLevel.ERROR
    }
    val rows = buildList {
        add(FactRow("Type", what))
        if (o.startedAtMs > 0) add(FactRow("Started", formatTimestamp(o.startedAtMs)))
        if (o.imageName.isNotBlank()) add(FactRow("Image", o.imageName))
        if (o.devicePath.isNotBlank()) add(FactRow("Drive", o.devicePath))
        if (o.message.isNotBlank()) add(FactRow("Summary", o.message))
    }
    return DashboardCard("Last operation", StatusLine(o.status.name, level), rows, note = "Only the most recent operation is kept.")
}

private fun verificationCard(i: DashboardInput): DashboardCard {
    val o = i.op
    val rows = mutableListOf<FactRow>()
    if (o.kind == OpKind.WRITE && o.status != OpStatus.IDLE && o.status != OpStatus.RUNNING) {
        val k = completionOf(o)
        val (text, lvl) = when (k) {
            Completion.WRITTEN_AND_VERIFIED -> "VERIFIED: read back from the drive and compared" to FindingLevel.OK
            Completion.WRITTEN_VERIFICATION_UNAVAILABLE -> "NOT PERFORMED" to FindingLevel.WARNING
            Completion.VERIFICATION_FAILED -> "FAILED: the drive does not match" to FindingLevel.ERROR
            else -> "No result: the operation did not finish" to FindingLevel.WARNING
        }
        rows += FactRow("Last write", text, lvl)
    }
    i.mediaCheck?.let { c ->
        rows += FactRow(
            "Boot Media Verifier (this session)",
            if (c.dataVerified) "Data matches the image" else "Data does NOT match the image",
            if (c.dataVerified) FindingLevel.OK else FindingLevel.ERROR,
        )
    }
    return if (rows.isEmpty()) {
        DashboardCard("Latest verification", null, emptyList(), note = "No verification result yet.")
    } else {
        DashboardCard("Latest verification", null, rows, note = "Data verification is not boot verification. Only starting a computer from the drive proves it boots.")
    }
}

fun buildDashboard(i: DashboardInput): DashboardModel {
    val engineOk = i.engineError == null
    val canWrite = engineOk && i.image?.writable == true && i.drive?.eligible == true
    val hint = if (!engineOk) "The BootForge engine is unavailable, so nothing can be written. (${i.engineError})" else readinessHint(
        engineAvailable = true, hasImage = i.imageName != null, imageWritable = i.image?.writable,
        drivePicked = i.driveSelected, driveChecked = i.drive != null, driveEligible = i.drive?.eligible,
    )
    return DashboardModel(
        usb = usbCard(i), device = deviceCard(i), iso = isoCard(i), lastOperation = opCard(i.op), verification = verificationCard(i),
        readiness = hint, canWrite = canWrite,
        canViewReport = i.op.status != OpStatus.IDLE && i.op.status != OpStatus.RUNNING,
    )
}
