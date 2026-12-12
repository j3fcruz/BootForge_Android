package com.patronhubdevs.bootforge

import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import org.json.JSONObject

enum class OpKind { WRITE, CAPACITY_TEST }

enum class OpStatus { IDLE, RUNNING, SUCCEEDED, FAILED, CANCELLED, INTERRUPTED }

data class OperationState(
    val status: OpStatus = OpStatus.IDLE,
    val imageName: String = "",
    val imageSize: Long = 0,
    val devicePath: String = "",
    val deviceFingerprint: String = "",
    val startedAtMs: Long = 0,
    val phase: Int = 0,
    val doneBytes: Long = 0,
    val totalBytes: Long = 0,
    val outcome: WriteOutcome? = null,
    val error: EngineError? = null,
    /** Durable human-readable summary, also what survives process death. */
    val message: String = "",
    /** What kind of operation the record describes. Records written by older versions are writes. */
    val kind: OpKind = OpKind.WRITE,
    val capacity: CapacityOutcome? = null,
    /** Start of the current phase and the bytes done then, for a per-phase measured rate. Not persisted. */
    val phaseStartedAtMs: Long = 0,
    val phaseStartBytes: Long = 0,
) {
    /** True only when read-back verification ran and matched. Anything else is UNVERIFIED. */
    val verifiedLabel: String
        get() = when {
            status != OpStatus.SUCCEEDED -> ""
            outcome?.verificationPerformed != true -> "UNVERIFIED"
            outcome.verified -> "VERIFIED"
            else -> "VERIFICATION FAILED"
        }
}

/** Durable storage for the operation record. [save] must return true only once the data is on disk. */
interface OperationStore {
    fun load(): String?
    fun save(json: String): Boolean
    fun clear(): Boolean
}

/** Native-side cancel hooks, injectable so the repository is testable without JNI. */
interface CancelSink {
    fun clear()
    fun cancel()
}

object NativeCancelSink : CancelSink {
    override fun clear() { if (NativeBridge.available) NativeBridge.nativeClearCancel() }
    override fun cancel() { if (NativeBridge.available) NativeBridge.nativeCancel() }
}

enum class BeginResult { STARTED, BUSY, PERSIST_FAILED }

/**
 * Single source of truth for the (single) destructive operation. After process death a RUNNING
 * record becomes INTERRUPTED: the target is treated as unusable and the write is never
 * resumed automatically (resuming could target a different device or a changed image).
 *
 * Persistence is synchronous and checked: the write must not start unless the RUNNING record
 * was durably stored, so an operation can never be in flight without a record of it.
 */
object OperationRepository {
    private const val PROGRESS_PERSIST_INTERVAL_MS = 2_000L

    private val _state = MutableStateFlow(OperationState())
    val state: StateFlow<OperationState> = _state.asStateFlow()

    private var store: OperationStore? = null
    internal var cancelSink: CancelSink = NativeCancelSink
    internal var clock: () -> Long = System::currentTimeMillis
    private var lastProgressPersist = 0L

    /** Installs the durable store and applies crash recovery. Idempotent. */
    @Synchronized
    fun install(s: OperationStore) {
        if (store != null) return
        store = s
        recover()
    }

    /** Test hook: forget everything. */
    @Synchronized
    internal fun uninstallForTest() {
        store = null
        _state.value = OperationState()
        cancelSink = NativeCancelSink
        clock = System::currentTimeMillis
    }

    private fun recover() {
        val raw = store?.load() ?: return
        val loaded = runCatching { fromJson(JSONObject(raw)) }.getOrNull()
        if (loaded == null) {
            // An unreadable record may hide an interrupted write: never discard it silently.
            _state.value = OperationState(
                status = OpStatus.INTERRUPTED,
                message = "The saved operation record is unreadable. If a write was in progress the drive may be partially overwritten. Write the image again from the start.",
            )
            return
        }
        _state.value = if (loaded.status == OpStatus.RUNNING) {
            loaded.copy(
                status = OpStatus.INTERRUPTED,
                message = if (loaded.kind == OpKind.CAPACITY_TEST) capacityInterruptedMessage(loaded.devicePath) else "The app or system stopped during the write to ${loaded.devicePath} " +
                    "(${loaded.doneBytes} of ${loaded.totalBytes} bytes had been written when last recorded). " +
                    "The drive is partially overwritten and must not be used as boot media. Select the drive again and write the image from the start.",
            ).also { persist(it) }
        } else {
            loaded
        }
    }

    val isRunning: Boolean get() = _state.value.status == OpStatus.RUNNING

    @Synchronized
    fun begin(imageName: String, imageSize: Long, devicePath: String, fingerprint: String, kind: OpKind = OpKind.WRITE): BeginResult {
        if (isRunning) return BeginResult.BUSY
        val st = store ?: return BeginResult.PERSIST_FAILED
        val s = OperationState(
            status = OpStatus.RUNNING, imageName = imageName, imageSize = imageSize, devicePath = devicePath,
            deviceFingerprint = fingerprint, startedAtMs = clock(), totalBytes = imageSize,
            phaseStartedAtMs = clock(), phaseStartBytes = 0, kind = kind,
            message = if (kind == OpKind.CAPACITY_TEST) "Testing the capacity of $devicePath" else "Writing $imageName to $devicePath",
        )
        // Durable commit first; only a successfully persisted record may authorise the write.
        if (!runCatching { st.save(toJson(s).toString()) }.getOrDefault(false)) return BeginResult.PERSIST_FAILED
        lastProgressPersist = clock()
        // Reset any stale cancel request *before* the operation becomes cancellable.
        cancelSink.clear()
        _state.value = s
        return BeginResult.STARTED
    }

    @Synchronized
    fun progress(phase: Int, done: Long, total: Long) {
        val cur = _state.value
        // A late progress callback must never resurrect a finished operation as RUNNING.
        if (cur.status != OpStatus.RUNNING) return
        val now0 = clock()
        val next = if (phase != cur.phase) {
            cur.copy(phase = phase, doneBytes = done, totalBytes = total, phaseStartedAtMs = now0, phaseStartBytes = done)
        } else {
            cur.copy(doneBytes = done, totalBytes = total)
        }
        _state.value = next
        val now = clock()
        if (next.status == OpStatus.RUNNING && now - lastProgressPersist >= PROGRESS_PERSIST_INTERVAL_MS) {
            lastProgressPersist = now
            persist(next) // best effort: refreshes recovery information
        }
    }

    @Synchronized
    fun finish(result: EngineResult<WriteOutcome>) {
        val cur = _state.value
        val next = when (result) {
            is EngineResult.Ok -> cur.copy(
                status = OpStatus.SUCCEEDED, outcome = result.value, error = null,
                message = when {
                    !result.value.verificationPerformed -> "Written but UNVERIFIED: read-back verification was disabled (boot not tested)"
                    result.value.verified && result.value.isExtraction ->
                        "Files copied and verified: ${result.value.filesVerified} files re-read and SHA-256 matched (UEFI only; boot not tested)"
                    result.value.verified -> "Written and verified byte-for-byte (boot not tested)"
                    else -> "Written, but verification FAILED. Do not use this drive"
                },
            )
            is EngineResult.Err -> cur.copy(
                status = if (result.error.cls == "Cancelled") OpStatus.CANCELLED else OpStatus.FAILED,
                error = result.error, outcome = null, message = result.error.message,
            )
        }
        _state.value = next
        persist(next)
    }

    @Synchronized
    fun finishCapacity(result: EngineResult<CapacityOutcome>) {
        val cur = _state.value
        val next = when (result) {
            is EngineResult.Ok -> cur.copy(
                status = OpStatus.SUCCEEDED, capacity = result.value, error = null, outcome = null,
                message = capacitySummaryLine(result.value),
            )
            is EngineResult.Err -> cur.copy(
                status = if (result.error.cls == "Cancelled") OpStatus.CANCELLED else OpStatus.FAILED,
                error = result.error, capacity = null, outcome = null, message = result.error.message,
            )
        }
        _state.value = next
        persist(next)
    }

    @Synchronized
    fun fail(message: String) {
        val cur = _state.value
        val next = cur.copy(
            status = OpStatus.FAILED,
            error = EngineError("App", message, "No data was written unless stated otherwise.", cur.doneBytes, cur.doneBytes > 0),
            message = message,
        )
        _state.value = next
        persist(next)
    }

    @Synchronized
    fun reset() {
        if (isRunning) return
        _state.value = OperationState()
        store?.clear()
    }

    /** Never lost: if the native write has not registered yet, the native layer remembers it. */
    fun requestCancel() {
        if (isRunning) cancelSink.cancel()
    }

    private fun persist(s: OperationState): Boolean =
        runCatching { store?.save(toJson(s).toString()) ?: false }.getOrDefault(false)

    private fun toJson(s: OperationState) = JSONObject()
        .put("status", s.status.name).put("imageName", s.imageName).put("imageSize", s.imageSize)
        .put("devicePath", s.devicePath).put("fingerprint", s.deviceFingerprint)
        .put("startedAt", s.startedAtMs).put("message", s.message)
        .put("phase", s.phase).put("doneBytes", s.doneBytes).put("totalBytes", s.totalBytes)
        .put("kind", s.kind.name)

    private fun fromJson(o: JSONObject) = OperationState(
        status = OpStatus.valueOf(o.getString("status")),
        imageName = o.optString("imageName", ""), imageSize = o.optLong("imageSize", 0),
        devicePath = o.optString("devicePath", ""), deviceFingerprint = o.optString("fingerprint", ""),
        startedAtMs = o.optLong("startedAt", 0), message = o.optString("message", ""),
        phase = o.optInt("phase", 0), doneBytes = o.optLong("doneBytes", 0), totalBytes = o.optLong("totalBytes", 0),
        kind = runCatching { OpKind.valueOf(o.optString("kind", "WRITE")) }.getOrDefault(OpKind.WRITE),
    )
}
