package com.patronhubdevs.bootforge

import org.json.JSONObject
import java.util.Locale

/**
 * Parsing and wording for the read-only drive tools (partition inspector, read speed, boot media check).
 * Pure Kotlin so it is unit-tested on a plain JVM.
 *
 * Wording rule that every function here follows: a result describes what was READ from the drive.
 * Nothing here ever says a drive "boots". Only starting a computer from it shows that.
 */

const val BOOT_NOT_VERIFIED_NOTE =
    "Boot was not tested. Only starting a computer from this drive shows whether it boots; BootForge cannot do that for you."

/** Why partition and boot-file details are limited on Android. Shown with every inspection. */
val ANDROID_LIMITATION_LINES = listOf(
    "BootForge reads the drive directly over USB, so it does not need Android to mount it. This works without root.",
    "While BootForge holds the drive, Android's file manager cannot open it. Unplug and reconnect to use it there again.",
    "File names are listed for FAT12/16/32 partitions only. NTFS, exFAT and Linux partitions are recognised but not opened.",
    "Encrypted partitions (BitLocker, LUKS) can be recognised but not read.",
    "Only drives that use USB Mass Storage Bulk-Only Transport can be read; UAS-only drives are not supported.",
)

private fun org.json.JSONObject.optStr(k: String): String? = if (!has(k) || isNull(k)) null else getString(k)
private fun org.json.JSONObject.optBool(k: String): Boolean? = if (!has(k) || isNull(k)) null else getBoolean(k)
private fun org.json.JSONObject.strs(k: String): List<String> {
    val a = optJSONArray(k) ?: return emptyList()
    return List(a.length()) { a.getString(it) }
}

data class PartitionRow(
    val index: Int,
    val startLba: Long,
    val sectors: Long,
    val sizeBytes: Long,
    val type: String,
    val name: String?,
    val bootableFlag: Boolean,
    val isEsp: Boolean,
    val filesystem: String?,
    val label: String?,
)

data class BootFileRow(val path: String, val size: Long, val partition: Int, val role: String)

data class MediaInspection(
    val blockSize: Int,
    val capacityBytes: Long,
    /** NONE, MBR, GPT, GPT_INVALID or MBR_INVALID. */
    val table: String,
    val gptValid: Boolean?,
    val gptBackupPresent: Boolean?,
    val diskSignature: String?,
    val partitions: List<PartitionRow>,
    val wholeDriveFilesystem: String?,
    val bootFiles: List<BootFileRow>,
    val uefiArchitectures: List<String>,
    val notes: List<String>,
    val vendorId: Int? = null,
    val productId: Int? = null,
)

private fun parseMedia(m: JSONObject, identity: JSONObject?): MediaInspection {
    val parts = m.optJSONArray("partitions")
    val files = m.optJSONArray("boot_files")
    return MediaInspection(
        blockSize = m.getInt("block_size"),
        capacityBytes = m.getLong("capacity_bytes"),
        table = m.getString("table"),
        gptValid = m.optBool("gpt_valid"),
        gptBackupPresent = m.optBool("gpt_backup_present"),
        diskSignature = m.optStr("disk_signature"),
        partitions = if (parts == null) emptyList() else List(parts.length()) { i ->
            val p = parts.getJSONObject(i)
            PartitionRow(
                index = p.getInt("index"), startLba = p.getLong("start_lba"), sectors = p.getLong("sectors"),
                sizeBytes = p.getLong("size_bytes"), type = p.optString("type", ""), name = p.optStr("name"),
                bootableFlag = p.optBoolean("bootable_flag", false), isEsp = p.optBoolean("is_esp", false),
                filesystem = p.optStr("filesystem"), label = p.optStr("label"),
            )
        },
        wholeDriveFilesystem = m.optStr("whole_drive_filesystem"),
        bootFiles = if (files == null) emptyList() else List(files.length()) { i ->
            val f = files.getJSONObject(i)
            BootFileRow(f.getString("path"), f.getLong("size"), f.optInt("partition", 0), f.optString("role", ""))
        },
        uefiArchitectures = m.strs("uefi_architectures"),
        notes = m.strs("notes"),
        vendorId = identity?.let { if (it.isNull("vendor_id")) null else it.getInt("vendor_id") },
        productId = identity?.let { if (it.isNull("product_id")) null else it.getInt("product_id") },
    )
}

fun parseMediaInspection(json: String): EngineResult<MediaInspection> {
    val o = JSONObject(json)
    if (!o.optBoolean("ok", false)) return EngineResult.Err(parseError(o))
    return EngineResult.Ok(parseMedia(o.getJSONObject("media"), o.optJSONObject("identity")))
}

data class ReadSpeedResult(val bytesRead: Long, val seconds: Double, val mibPerSecond: Double, val slowestMibPerSecond: Double)

fun parseReadSpeed(json: String): EngineResult<ReadSpeedResult> {
    val o = JSONObject(json)
    if (!o.optBoolean("ok", false)) return EngineResult.Err(parseError(o))
    return EngineResult.Ok(
        ReadSpeedResult(o.getLong("bytes_read"), o.getDouble("seconds"), o.getDouble("mib_per_s"), o.getDouble("slowest_mib_per_s")),
    )
}

data class BootMediaCheck(
    /** The drive's contents equal the image. This is NOT a statement that the drive boots. */
    val dataVerified: Boolean,
    /** RawWrite or IsoExtract. */
    val method: String,
    val firstMismatch: Long?,
    val bytesCompared: Long,
    val files: Long,
    val checks: List<String>,
    /** Why an extraction check failed, when it did. */
    val reason: String?,
    val media: MediaInspection,
)

fun parseBootMediaCheck(json: String): EngineResult<BootMediaCheck> {
    val o = JSONObject(json)
    if (!o.optBoolean("ok", false)) return EngineResult.Err(parseError(o))
    val d = o.getJSONObject("detail")
    return EngineResult.Ok(
        BootMediaCheck(
            // The native layer reports boot_verified=false always; it is deliberately not read here, so a future
            // change on the native side cannot make this app say a drive boots.
            dataVerified = o.getBoolean("data_verified"),
            method = d.optString("method", ""),
            firstMismatch = if (!d.has("first_mismatch") || d.isNull("first_mismatch")) null else d.getLong("first_mismatch"),
            bytesCompared = d.optLong("bytes_compared", 0),
            files = d.optLong("files", 0),
            checks = d.strs("checks"),
            reason = d.optStr("reason"),
            media = parseMedia(o.getJSONObject("media"), null),
        ),
    )
}

enum class FindingLevel { OK, WARNING, INFO, ERROR }
data class Finding(val level: FindingLevel, val text: String)

fun bootMediaHeadline(c: BootMediaCheck): String =
    if (c.dataVerified) "Data matches the image" else "Data does NOT match the image"

fun bootMediaDataLine(c: BootMediaCheck): String = when {
    c.dataVerified && c.method == "IsoExtract" ->
        "Every file on the drive was read back and its SHA-256 equals the file in the image (${c.files} files). The partition table and file system structure match what BootForge writes."
    c.dataVerified ->
        "All ${formatSize(c.bytesCompared)} of the image were read back from the drive and are identical to the image."
    c.method == "IsoExtract" ->
        "The drive does not hold what extracting this image would produce: ${c.reason ?: "a difference was found"}. It was not made from this image by BootForge, or it is damaged."
    c.firstMismatch != null ->
        "The drive differs from the image at byte ${c.firstMismatch}. It was written from a different image, or it is damaged. Do not rely on it."
    else -> "The drive does not match the image."
}

/** Structure findings that matter for starting a computer from the drive. None of them is a boot test. */
fun bootMediaFindings(c: BootMediaCheck): List<Finding> {
    val m = c.media
    val out = mutableListOf<Finding>()
    when (m.table) {
        "GPT" -> out += Finding(if (m.gptValid == true) FindingLevel.OK else FindingLevel.WARNING, if (m.gptValid == true) "GPT partition table is valid." else "GPT partition table has problems.")
        "MBR" -> out += Finding(FindingLevel.INFO, "MBR partition table.")
        "NONE" -> out += Finding(FindingLevel.INFO, "No partition table (the file system or image starts at the first block).")
        else -> out += Finding(FindingLevel.WARNING, "The partition table is damaged (${m.table}).")
    }
    if (c.method == "IsoExtract") {
        val esp = m.partitions.firstOrNull { it.isEsp }
        out += if (esp == null) Finding(FindingLevel.WARNING, "No EFI System Partition. UEFI firmware will not look for a boot loader on this drive.")
        else Finding(FindingLevel.OK, "EFI System Partition present (${esp.filesystem ?: "unknown file system"}).")
        out += if (m.uefiArchitectures.isEmpty()) Finding(FindingLevel.WARNING, "No UEFI fallback loader (EFI/BOOT/BOOTX64.EFI or similar) was found. UEFI firmware may not find the boot loader by itself.")
        else Finding(FindingLevel.OK, "UEFI fallback loader found for: ${m.uefiArchitectures.joinToString()}.")
        out += Finding(FindingLevel.INFO, "Extracted media is UEFI only. It has no legacy BIOS boot code.")
    } else {
        out += Finding(FindingLevel.INFO, "A raw copy takes its boot structure from the image itself; boot files inside non-FAT partitions are not listed.")
        if (m.uefiArchitectures.isNotEmpty()) out += Finding(FindingLevel.OK, "UEFI fallback loader found for: ${m.uefiArchitectures.joinToString()}.")
    }
    m.notes.filter { it.contains("problem", true) || it.contains("beyond", true) || it.contains("No backup") }
        .forEach { out += Finding(FindingLevel.WARNING, it) }
    return out
}

fun usbIdText(vendorId: Int?, productId: Int?): String =
    if (vendorId == null || productId == null) "not reported"
    else String.format(Locale.US, "%04x:%04x", vendorId, productId)

fun mbPerSecond(mibPerSecond: Double): String = String.format(Locale.US, "%.1f MB/s", mibPerSecond * 1.048576)

fun tableDescription(t: String): String = when (t) {
    "GPT" -> "GPT"
    "MBR" -> "MBR"
    "NONE" -> "none"
    "GPT_INVALID" -> "GPT (damaged)"
    "MBR_INVALID" -> "MBR (damaged)"
    else -> t
}

fun readSpeedText(r: ReadSpeedResult): String =
    "Read ${mbPerSecond(r.mibPerSecond)} over the first ${formatSize(r.bytesRead)} of the drive; slowest second ${mbPerSecond(r.slowestMibPerSecond)}."

/** What the person can do when a read-only tool stops, by error class. */
fun toolErrorAdvice(e: EngineError): String = when {
    e.cls == "Disconnected" -> "The drive was disconnected. Nothing was changed. Reconnect it, select it again and rerun the tool."
    e.cls == "Cancelled" -> "Cancelled. Nothing was changed."
    e.recovery != null -> e.recovery
    else -> "Nothing was changed."
}

/** State of one tool run, shared by every tool screen. At most one of [result] and [error] is set. */
data class ToolRun<T>(
    val running: Boolean = false,
    val done: Long = 0,
    val total: Long = 0,
    val result: T? = null,
    val error: String? = null,
)

const val SPEED_TEST_DEFAULT_MIB = 128
val SPEED_TEST_SIZES_MIB = listOf(32, 128, 512, 1024)

/** Why a drive tool cannot start now, or null when it can. */
fun driveToolBlockedReason(engineAvailable: Boolean, driveSelected: Boolean, driveSupported: Boolean, operationRunning: Boolean, toolBusy: Boolean): String? = when {
    !engineAvailable -> "The BootForge engine is unavailable."
    operationRunning -> "A write or capacity test is running. Wait for it to finish."
    toolBusy -> "Another tool is running."
    !driveSelected -> "Select a USB drive first."
    !driveSupported -> "This drive is not supported (it must use USB Mass Storage Bulk-Only Transport)."
    else -> null
}
