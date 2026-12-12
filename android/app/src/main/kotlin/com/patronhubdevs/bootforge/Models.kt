package com.patronhubdevs.bootforge

import org.json.JSONObject

/** Failure reported by the native engine. */
data class EngineError(
    val cls: String,
    val message: String,
    val recovery: String?,
    val bytesWritten: Long,
    val targetModified: Boolean,
)

sealed class EngineResult<out T> {
    data class Ok<T>(val value: T) : EngineResult<T>()
    data class Err(val error: EngineError) : EngineResult<Nothing>()
}

private fun JSONObject.optStringOrNull(k: String): String? =
    if (!has(k) || isNull(k)) null else getString(k)

internal fun parseError(o: JSONObject): EngineError {
    val e = o.optJSONObject("error")
    return EngineError(
        cls = e?.optString("class", "Unknown") ?: "Unknown",
        message = e?.optString("message", "unknown error") ?: "unknown error",
        recovery = e?.optStringOrNull("recovery"),
        bytesWritten = e?.optLong("bytes_written", 0) ?: 0,
        targetModified = e?.optBoolean("target_modified", false) ?: false,
    )
}

data class ImageAnalysis(
    val sizeBytes: Long,
    val container: String,
    val hybrid: String,
    val os: String,
    val arch: List<String>,
    val volumeId: String?,
    val biosBoot: Boolean?,
    val efiBoot: Boolean?,
    val rawWriteViable: Boolean,
    val warnings: List<String>,
    val profile: String?,
    val method: String?,
    val executable: Boolean,
    val reasons: List<String>,
    /** One of SUPPORTED, SUPPORTED_WITH_LIMITATIONS, UNSUPPORTED, UNKNOWN, INVALID_IMAGE. */
    val compatibility: String = "UNKNOWN",
    val compatibilityExplanation: String = "",
    /** Engine's evidence-based classification; null when the native library predates it. */
    val classification: MediaClassification? = null,
    /** What the chosen preparation profile provides and cannot do; null when there is no profile. */
    val profileDetail: ProfileDetail? = null,
    /** Which writing strategy would run and which matching strategies are not in this build; null for older native libraries. */
    val strategy: StrategyReport? = null,
    /** Windows image files (boot.wim, install.wim, ...) found inside the image. */
    val wimFiles: List<WimFileInfo> = emptyList(),
)

data class WimFileInfo(
    val path: String,
    val size: Long,
    val valid: Boolean,
    val images: Long?,
    val compression: String?,
)

/** Result of the engine's strategy selection. [fallback] is always "none": the engine never switches strategy on its own. */
data class StrategyReport(
    val selected: String?,
    val selectedName: String?,
    val fallback: String,
    val candidates: List<StrategyCandidate>,
)

data class StrategyCandidate(
    val id: String,
    val name: String,
    /** IMPLEMENTED or NOT_IMPLEMENTED. */
    val status: String,
    /** The image's structure matches what the strategy takes as input. */
    val applies: Boolean,
    val usable: Boolean,
    val why: List<String>,
    val blockedBy: String?,
)

/** VERIFIED_HYBRID, WINDOWS_INSTALLER, WINPE_COMPATIBLE, RESCUE_MEDIA, NON_HYBRID_BOOTABLE, UNKNOWN or UNSUPPORTED. */
data class MediaClassification(
    val mediaClass: String,
    /** HIGH, MEDIUM or LOW. */
    val confidence: String,
    /** A name hint such as "Linux Mint". Taken from the volume label, so only a hint. */
    val family: String?,
    val evidence: List<String>,
    val limitations: List<String>,
    /** Boot environments found in the structure (an image can have several), such as WINDOWS_PE_BOOT_SET or GRUB_MENU. */
    val environments: List<String> = emptyList(),
)

data class ProfileDetail(
    val name: String,
    val characteristics: String,
    val partitionScheme: String,
    val filesystem: String,
    val biosBoot: String,
    val uefiBoot: String,
    val secureBoot: String,
    val externalTools: String,
    val verification: String,
    val knownLimitations: String,
)

private fun JSONObject.strings(k: String): List<String> {
    val a = optJSONArray(k) ?: return emptyList()
    return List(a.length()) { a.getString(it) }
}

fun parseImageAnalysis(json: String): EngineResult<ImageAnalysis> {
    val o = JSONObject(json)
    if (!o.optBoolean("ok", false)) return EngineResult.Err(parseError(o))
    val r = o.getJSONObject("report")
    val rec = o.getJSONObject("recommendation")
    return EngineResult.Ok(
        ImageAnalysis(
            sizeBytes = r.getLong("size_bytes"),
            container = r.getString("container"),
            hybrid = r.getString("hybrid"),
            os = r.getString("os"),
            arch = r.strings("arch"),
            volumeId = r.optStringOrNull("volume_id"),
            biosBoot = if (r.isNull("bios_boot")) null else r.getBoolean("bios_boot"),
            efiBoot = if (r.isNull("efi_boot")) null else r.getBoolean("efi_boot"),
            rawWriteViable = r.getBoolean("raw_write_viable"),
            warnings = r.strings("warnings"),
            profile = rec.optStringOrNull("profile"),
            method = rec.optStringOrNull("method"),
            executable = rec.getBoolean("executable"),
            reasons = rec.strings("reasons"),
            compatibility = o.optJSONObject("compatibility")?.optString("level", "UNKNOWN") ?: "UNKNOWN",
            compatibilityExplanation = o.optJSONObject("compatibility")?.optString("explanation", "") ?: "",
            classification = o.optJSONObject("classification")?.let { c ->
                MediaClassification(
                    mediaClass = c.optString("class", "UNKNOWN"),
                    confidence = c.optString("confidence", "LOW"),
                    family = c.optStringOrNull("family"),
                    evidence = c.strings("evidence"),
                    limitations = c.strings("limitations"),
                    environments = c.strings("environments"),
                )
            },
            wimFiles = o.optJSONObject("classification")?.optJSONArray("wim")?.let { w ->
                List(w.length()) { i ->
                    val x = w.getJSONObject(i)
                    WimFileInfo(
                        path = x.optString("path", ""), size = x.optLong("size", 0), valid = x.optBoolean("valid", false),
                        images = if (!x.has("images") || x.isNull("images")) null else x.getLong("images"),
                        compression = x.optStringOrNull("compression"),
                    )
                }
            } ?: emptyList(),
            strategy = o.optJSONObject("strategy")?.let { s ->
                val arr = s.optJSONArray("candidates")
                StrategyReport(
                    selected = s.optStringOrNull("selected"),
                    selectedName = s.optStringOrNull("selected_name"),
                    fallback = s.optString("fallback", "none"),
                    candidates = if (arr == null) emptyList() else List(arr.length()) { i ->
                        val c = arr.getJSONObject(i)
                        StrategyCandidate(
                            id = c.optString("id"),
                            name = c.optString("name"),
                            status = c.optString("status", "NOT_IMPLEMENTED"),
                            applies = c.optBoolean("applies", false),
                            usable = c.optBoolean("usable", false),
                            why = c.strings("why"),
                            blockedBy = c.optStringOrNull("blocked_by"),
                        )
                    },
                )
            },
            profileDetail = o.optJSONObject("profile_detail")?.let { p ->
                ProfileDetail(
                    name = p.optString("name"),
                    characteristics = p.optString("characteristics"),
                    partitionScheme = p.optString("partition_scheme"),
                    filesystem = p.optString("filesystem"),
                    biosBoot = p.optString("bios_boot"),
                    uefiBoot = p.optString("uefi_boot"),
                    secureBoot = p.optString("secure_boot"),
                    externalTools = p.optString("external_tools"),
                    verification = p.optString("verification"),
                    knownLimitations = p.optString("known_limitations"),
                )
            },
        ),
    )
}

data class DeviceProbe(
    val path: String,
    val vendor: String,
    val model: String,
    val serial: String?,
    val vendorId: Int?,
    val productId: Int?,
    val capacityBytes: Long,
    val blockSize: Int,
    val connection: String,
    val fingerprint: String,
    val confirmationPhrase: String,
    /** False when the engine's safety policy refuses this drive (e.g. no unique serial). */
    val eligible: Boolean,
    val ineligibleReason: String?,
    val syncCacheSupported: Boolean,
    val log: List<String>,
    /** True/false as reported by the drive (MODE SENSE); null when the drive did not say. */
    val writeProtected: Boolean? = null,
    /** The capacity test accepts drives the write path refuses (no serial number); false for system disks etc. */
    val capacityTestEligible: Boolean = false,
    val capacityTestReason: String? = null,
    /** Weak, non-destructive hints (missing serial, generic names). Not proof either way. */
    val indicators: List<String> = emptyList(),
)

fun parseDeviceProbe(json: String): EngineResult<DeviceProbe> {
    val o = JSONObject(json)
    if (!o.optBoolean("ok", false)) return EngineResult.Err(parseError(o))
    val i = o.getJSONObject("identity")
    return EngineResult.Ok(
        DeviceProbe(
            path = i.getString("path"),
            vendor = i.optString("vendor", ""),
            model = i.optString("model", ""),
            serial = i.optStringOrNull("serial"),
            vendorId = if (i.isNull("vendor_id")) null else i.getInt("vendor_id"),
            productId = if (i.isNull("product_id")) null else i.getInt("product_id"),
            capacityBytes = i.getLong("capacity_bytes"),
            blockSize = i.getInt("logical_block_size"),
            connection = i.getString("connection"),
            fingerprint = o.getString("fingerprint"),
            confirmationPhrase = o.getString("confirmation_phrase"),
            eligible = o.optBoolean("eligible", false),
            ineligibleReason = o.optStringOrNull("ineligible_reason"),
            syncCacheSupported = o.optBoolean("sync_cache_supported", true),
            log = o.strings("log"),
            writeProtected = if (o.isNull("write_protected") || !o.has("write_protected")) null else o.getBoolean("write_protected"),
            capacityTestEligible = o.optBoolean("capacity_test_eligible", false),
            capacityTestReason = o.optStringOrNull("capacity_test_reason"),
            indicators = o.strings("indicators"),
        ),
    )
}

data class WriteOutcome(
    val imageBytes: Long,
    /** SHA-256 of the whole image; only present for raw writes (extraction verifies per file). */
    val sha256: String?,
    val verified: Boolean,
    val verificationPerformed: Boolean,
    val seconds: Double,
    val mibPerSecond: Double,
    val bufferBytes: Long,
    val syncCacheSupported: Boolean,
    val bootTested: Boolean,
    val log: List<String>,
    /** "RawWrite" or "IsoExtract". */
    val method: String = "RawWrite",
    val files: Long = 0,
    val directories: Long = 0,
    val filesVerified: Long = 0,
    val sourceFilesystem: String? = null,
    val volumeLabel: String? = null,
    val uefiOnly: Boolean = false,
) {
    val isExtraction: Boolean get() = method == "IsoExtract"
}

fun parseWriteOutcome(json: String): EngineResult<WriteOutcome> {
    val o = JSONObject(json)
    if (!o.optBoolean("ok", false)) return EngineResult.Err(parseError(o))
    return EngineResult.Ok(
        WriteOutcome(
            imageBytes = o.getLong("image_bytes"),
            sha256 = if (o.isNull("sha256")) null else o.optString("sha256", ""),
            verified = o.getBoolean("verified"),
            verificationPerformed = o.getBoolean("verification_performed"),
            seconds = o.getDouble("seconds"),
            mibPerSecond = o.getDouble("mib_per_s"),
            bufferBytes = o.optLong("buffer_bytes", 0),
            syncCacheSupported = o.optBoolean("sync_cache_supported", true),
            bootTested = o.optBoolean("boot_tested", false),
            log = o.strings("log"),
            method = o.optString("method", "RawWrite"),
            files = o.optLong("files", 0),
            directories = o.optLong("directories", 0),
            filesVerified = o.optLong("files_verified", 0),
            sourceFilesystem = if (o.isNull("source_filesystem")) null else o.optString("source_filesystem", ""),
            volumeLabel = if (o.isNull("volume_label")) null else o.optString("volume_label", ""),
            uefiOnly = o.optBoolean("uefi_only", false),
        ),
    )
}

/** Request JSON for nativeWriteImage; values are escaped by org.json. */
fun buildWriteRequest(
    fingerprint: String,
    typedPhrase: String,
    imageName: String,
    imageSize: Long,
    method: String,
    verify: Boolean,
    bufferBytes: Long,
    maxTransferBytes: Long,
): String = JSONObject()
    .put("expected_fingerprint", fingerprint)
    .put("typed_phrase", typedPhrase)
    .put("image_name", imageName)
    .put("expected_image_size", imageSize)
    .put("method", method)
    .put("verify", verify)
    .put("buffer_bytes", bufferBytes)
    .put("max_transfer_bytes", maxTransferBytes)
    .toString()

fun buildDeviceInfo(path: String, vendorId: Int, productId: Int, serial: String?): String = JSONObject()
    .put("path", path)
    .put("vendor_id", vendorId)
    .put("product_id", productId)
    .put("serial", serial ?: JSONObject.NULL)
    .toString()

/** Result of a capacity test. [verdict] is VERIFIED_FULL, NO_PROBLEM_IN_SAMPLE or CAPACITY_MISMATCH. */
data class CapacityOutcome(
    /** QUICK or FULL. */
    val mode: String,
    val verdict: String,
    /** ADDRESS_WRAP or NOT_STORED when the verdict is CAPACITY_MISMATCH. */
    val failure: String?,
    val reportedBytes: Long,
    val blockSize: Int,
    val bytesTested: Long,
    val firstBadLba: Long?,
    /** Exact real size (full test only). */
    val realBytes: Long?,
    /** Quick test: the real size lies between these. */
    val realBytesMin: Long?,
    val realBytesMax: Long?,
    val writeMiBPerSecond: Double,
    val readMiBPerSecond: Double,
    val seconds: Double,
    val indicators: List<String>,
    val log: List<String>,
)

private fun JSONObject.optLongOrNull(k: String): Long? = if (!has(k) || isNull(k)) null else getLong(k)

fun parseCapacityOutcome(json: String): EngineResult<CapacityOutcome> {
    val o = JSONObject(json)
    if (!o.optBoolean("ok", false)) return EngineResult.Err(parseError(o))
    return EngineResult.Ok(
        CapacityOutcome(
            mode = o.optString("mode", "FULL"),
            verdict = o.getString("verdict"),
            failure = o.optStringOrNull("failure"),
            reportedBytes = o.getLong("reported_bytes"),
            blockSize = o.optInt("block_size", 512),
            bytesTested = o.getLong("bytes_tested"),
            firstBadLba = o.optLongOrNull("first_bad_lba"),
            realBytes = o.optLongOrNull("real_bytes"),
            realBytesMin = o.optLongOrNull("real_bytes_min"),
            realBytesMax = o.optLongOrNull("real_bytes_max"),
            writeMiBPerSecond = o.optDouble("write_mib_per_s", 0.0),
            readMiBPerSecond = o.optDouble("read_mib_per_s", 0.0),
            seconds = o.optDouble("seconds", 0.0),
            indicators = o.strings("indicators"),
            log = o.strings("log"),
        ),
    )
}

/** Request JSON for nativeCapacityTest; [mode] is "QUICK" or "FULL". */
fun buildCapacityRequest(
    fingerprint: String,
    typedPhrase: String,
    mode: String,
    bufferBytes: Long,
    maxTransferBytes: Long,
): String = JSONObject()
    .put("expected_fingerprint", fingerprint)
    .put("typed_phrase", typedPhrase)
    .put("mode", mode)
    .put("buffer_bytes", bufferBytes)
    .put("max_transfer_bytes", maxTransferBytes)
    .toString()
