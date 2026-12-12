package com.patronhubdevs.bootforge

import android.app.Application
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.hardware.usb.UsbDevice
import android.hardware.usb.UsbManager
import android.net.Uri
import android.provider.OpenableColumns
import androidx.core.content.ContextCompat
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.util.concurrent.atomic.AtomicBoolean


data class DeviceEntry(
    val deviceName: String,
    val label: String,
    val supported: Boolean,
    val reason: String?,
    val permitted: Boolean,
)

data class UiState(
    val screen: Screen = Screen.Dashboard,
    val imageUri: Uri? = null,
    val imageName: String? = null,
    val analysis: ImageAnalysis? = null,
    val analysisError: String? = null,
    val devices: List<DeviceEntry> = emptyList(),
    val selected: DeviceEntry? = null,
    val probe: DeviceProbe? = null,
    val probeError: String? = null,
    val verify: Boolean = true,
    val bufferMiB: Int = 1,
    val maxTransferKiB: Int = 256,
    val typedPhrase: String = "",
    val busy: Boolean = false,
    /** Null when the native engine loaded; otherwise the reason. While set, nothing destructive is possible. */
    val engineError: String? = NativeBridge.loadError,
    /** Monotonic count of USB attach/detach events seen; a probe is only valid for the count it was taken at. */
    val usbEpoch: Int = 0,
    val probeEpoch: Int = -1,
    /** USB device name of the drive being written, kept after the selection is cleared by a detach. */
    val activeDeviceName: String? = null,
    /** QUICK or FULL; the full test is conclusive, the quick one only samples. */
    val capacityMode: String = CAPACITY_QUICK,
    /** True while any tool run (read-only drive tool, checksum or speed test) is in progress. */
    val toolBusy: Boolean = false,
    /** Start time of the finished operation whose report the user chose to look past, or -1. */
    val reportPostponedFor: Long = -1,
    val partitionRun: ToolRun<MediaInspection> = ToolRun(),
    val readSpeedRun: ToolRun<ReadSpeedResult> = ToolRun(),
    val bootCheckRun: ToolRun<BootMediaCheck> = ToolRun(),
    val writeSpeedRun: ToolRun<SpeedOutcome> = ToolRun(),
    val checksumRun: ToolRun<ChecksumOutcome.Done> = ToolRun(),
    val checksumFileName: String? = null,
    val checksumExpected: String = "",
    val speedFolderUri: Uri? = null,
    val speedFolderName: String? = null,
    val speedSizeMiB: Int = SPEED_TEST_DEFAULT_MIB,
    /** Latest battery reading from Android (updated by the system's battery broadcast). Unknown until the first reading. */
    val battery: BatterySnapshot = BatterySnapshot(null, null, null),
    /** The low-battery dialog to show, or null. Set only when starting a write was requested. */
    val batteryPrompt: BatteryPrompt? = null,
)

class MainViewModel(app: Application) : AndroidViewModel(app) {
    private val ctx: Context get() = getApplication()
    private val usb: UsbManager get() = ctx.getSystemService(Context.USB_SERVICE) as UsbManager

    private val _ui = MutableStateFlow(UiState())
    val ui: StateFlow<UiState> = _ui.asStateFlow()

    private val receiver = object : BroadcastReceiver() {
        override fun onReceive(c: Context, i: Intent) {
            when (i.action) {
                UsbHost.ACTION_PERMISSION -> {
                    if (i.getBooleanExtra(UsbManager.EXTRA_PERMISSION_GRANTED, false)) probeSelected()
                    else _ui.update { it.copy(probeError = "USB permission was denied.", busy = false) }
                }
                // Any attach/detach may mean a different physical drive: drop the selection, the probe
                // and any typed confirmation. The user must select and confirm again.
                else -> {
                    _ui.update {
                        it.copy(
                            usbEpoch = it.usbEpoch + 1, selected = null, probe = null, probeError = null, typedPhrase = "",
                            // Results describe the drive that was attached; they must not outlive it.
                            partitionRun = if (it.partitionRun.running) it.partitionRun else ToolRun(),
                            readSpeedRun = if (it.readSpeedRun.running) it.readSpeedRun else ToolRun(),
                            bootCheckRun = if (it.bootCheckRun.running) it.bootCheckRun else ToolRun(),
                        )
                    }
                    refreshDevices()
                }
            }
        }
    }

    /** Reads the real battery state every time it is called; used for the check immediately before a write starts. */
    private val batteryReader: BatteryReader get() = AndroidBatteryReader(ctx)

    /** Keeps the on-screen battery indicator current. Only displays; the start decision always takes a fresh reading. */
    private val batteryReceiver = object : BroadcastReceiver() {
        override fun onReceive(c: Context, i: Intent) {
            _ui.update { it.copy(battery = batterySnapshotOf(i)) }
        }
    }

    init {
        OperationRepository.init(ctx)
        val filter = IntentFilter().apply {
            addAction(UsbHost.ACTION_PERMISSION)
            addAction(UsbManager.ACTION_USB_DEVICE_ATTACHED)
            addAction(UsbManager.ACTION_USB_DEVICE_DETACHED)
        }
        ContextCompat.registerReceiver(ctx, receiver, filter, ContextCompat.RECEIVER_NOT_EXPORTED)
        // ACTION_BATTERY_CHANGED is sticky: registering delivers the current reading straight away.
        ContextCompat.registerReceiver(ctx, batteryReceiver, IntentFilter(Intent.ACTION_BATTERY_CHANGED), ContextCompat.RECEIVER_NOT_EXPORTED)
        refreshDevices()
    }

    override fun onCleared() {
        runCatching { ctx.unregisterReceiver(receiver) }
        runCatching { ctx.unregisterReceiver(batteryReceiver) }
        super.onCleared()
    }

    fun go(s: Screen) {
        _ui.update { it.copy(screen = s) }
        // Entering confirmation always re-probes, so the identity shown is the drive that is attached right now.
        if ((s == Screen.Confirm || s == Screen.CapacityTest) && _ui.value.selected != null) probeSelected()
    }

    /**
     * Sidebar and drawer navigation. A finished operation's report normally takes over the screen; choosing a
     * destination while one is pending postpones that report (the Dashboard offers "View report").
     */
    fun navigate(s: Screen) {
        val op = OperationRepository.state.value
        if (op.status != OpStatus.IDLE && op.status != OpStatus.RUNNING) {
            _ui.update { it.copy(reportPostponedFor = op.startedAtMs) }
        }
        go(s)
    }

    fun showReport() = _ui.update { it.copy(reportPostponedFor = -1, screen = Screen.Report) }

    fun refreshDevices() {
        val entries = UsbHost.scan(usb).map { s ->
            val d: UsbDevice = s.device
            DeviceEntry(
                deviceName = d.deviceName,
                label = "%04x:%04x %s".format(d.vendorId, d.productId, d.productName ?: "USB device"),
                supported = s is UsbHost.Support.Supported,
                reason = (s as? UsbHost.Support.Unsupported)?.reason,
                permitted = usb.hasPermission(d),
            )
        }
        _ui.update { st ->
            val sel = st.selected?.let { old -> entries.firstOrNull { it.deviceName == old.deviceName } }
            // A replaced or removed device invalidates the probe and any typed confirmation.
            st.copy(devices = entries, selected = sel, probe = if (sel == null) null else st.probe,
                typedPhrase = if (sel == null) "" else st.typedPhrase)
        }
    }

    fun pickImage(uri: Uri) = viewModelScope.launch {
        if (!NativeBridge.available) {
            _ui.update { it.copy(busy = false, imageUri = uri, analysis = null, analysisError = "The BootForge engine is unavailable (${NativeBridge.loadError}).") }
            return@launch
        }
        val cr = ctx.contentResolver
        _ui.update { it.copy(busy = true, imageUri = uri, analysis = null, analysisError = null, typedPhrase = "") }
        val (name, result) = withContext(Dispatchers.IO) {
            val name = cr.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use {
                if (it.moveToFirst()) it.getString(0) else null
            } ?: "image"
            val pfd = runCatching { cr.openFileDescriptor(uri, "r") }.getOrNull()
            if (pfd == null) name to EngineResult.Err(EngineError("Source", "Cannot open the selected file.", null, 0, false))
            else name to runCatching { parseImageAnalysis(NativeBridge.nativeInspectImage(pfd.detachFd())) }
                .getOrElse { EngineResult.Err(EngineError("Engine", "Inspection failed: ${it.message}", null, 0, false)) }
        }
        _ui.update {
            when (result) {
                is EngineResult.Ok -> it.copy(busy = false, imageName = name, analysis = result.value)
                is EngineResult.Err -> it.copy(busy = false, imageName = name, analysisError = result.error.message)
            }
        }
    }

    fun selectDevice(e: DeviceEntry) {
        _ui.update { it.copy(selected = e, probe = null, probeError = null, typedPhrase = "") }
        if (!e.supported || !NativeBridge.available) return
        val d = usb.deviceList[e.deviceName] ?: return refreshDevices()
        if (usb.hasPermission(d)) probeSelected() else UsbHost.requestPermission(ctx, usb, d)
    }

    /** Re-probe the selected drive (also used to refresh identity right before confirmation). */
    fun probeSelected() {
        val sel = _ui.value.selected ?: return
        if (!NativeBridge.available) {
            _ui.update { it.copy(busy = false, probeError = "The BootForge engine is unavailable (${NativeBridge.loadError}).") }
            return
        }
        val epoch = _ui.value.usbEpoch
        viewModelScope.launch {
            _ui.update { it.copy(busy = true, probeError = null) }
            val result = withContext(Dispatchers.IO) {
                val target = UsbHost.scan(usb).firstOrNull { it.device.deviceName == sel.deviceName }
                    as? UsbHost.Support.Supported ?: return@withContext EngineResult.Err(
                        EngineError("Device", "The drive is not available or not supported.", null, 0, false),
                    )
                try {
                    UsbHost.open(usb, target.storage).use { o ->
                        parseDeviceProbe(NativeBridge.nativeProbeDevice(o.transport(), UsbHost.deviceInfoJson(target.storage)))
                    }
                } catch (e: UsbHost.OpenFailure) {
                    EngineResult.Err(EngineError("Device", e.message ?: "cannot open device", null, 0, false))
                }
            }
            _ui.update {
                when (result) {
                    // A USB attach/detach since this probe began means it may describe a different drive: discard it.
                    is EngineResult.Ok -> if (it.usbEpoch != epoch) it.copy(busy = false, probe = null, selected = null)
                    else it.copy(busy = false, probe = result.value, probeEpoch = epoch, probeError = null, selected = sel.copy(permitted = true))
                    is EngineResult.Err -> it.copy(busy = false, probe = null, probeError = result.error.message)
                }
            }
        }
    }

    fun setVerify(v: Boolean) = _ui.update { it.copy(verify = v) }
    fun setBufferMiB(v: Int) = _ui.update { it.copy(bufferMiB = v.coerceIn(1, 4)) }
    fun setMaxTransferKiB(v: Int) = _ui.update { it.copy(maxTransferKiB = v) }
    fun setTyped(s: String) = _ui.update { it.copy(typedPhrase = s) }
    fun setCapacityMode(m: String) = _ui.update { it.copy(capacityMode = if (m == CAPACITY_FULL) CAPACITY_FULL else CAPACITY_QUICK) }

    /** Why the capacity test cannot start right now, or null when it can. */
    fun capacityBlocker(): String? {
        val s = _ui.value
        val p = s.probe
        val fresh = p != null && s.probeEpoch == s.usbEpoch
        return capacityBlockedReason(NativeBridge.available, fresh, p?.capacityTestEligible == true, p?.capacityTestReason, OperationRepository.isRunning)
    }

    fun canStartCapacity(): Boolean {
        val s = _ui.value
        val p = s.probe ?: return false
        return capacityBlocker() == null && s.typedPhrase.trim() == p.confirmationPhrase
    }

    /** Hands the confirmed capacity test to the foreground service. The native layer re-verifies the device identity. */
    fun startCapacityTest() = guardedStart(OpKind.CAPACITY_TEST, null)

    private fun launchCapacityTest() {
        val s = _ui.value
        val probe = s.probe ?: return
        if (!canStartCapacity()) return
        val request = buildCapacityRequest(
            fingerprint = probe.fingerprint, typedPhrase = s.typedPhrase.trim(), mode = s.capacityMode,
            bufferBytes = 1L shl 20, maxTransferBytes = s.maxTransferKiB.toLong() shl 10,
        )
        val i = Intent(ctx, WriteService::class.java).setAction(WriteService.ACTION_START_CAPACITY)
            .putExtra(WriteService.EXTRA_IMAGE_SIZE, probe.capacityBytes)
            .putExtra(WriteService.EXTRA_DEVICE_NAME, s.selected?.deviceName)
            .putExtra(WriteService.EXTRA_FINGERPRINT, probe.fingerprint)
            .putExtra(WriteService.EXTRA_REQUEST_JSON, request)
        ContextCompat.startForegroundService(ctx, i)
        _ui.update { it.copy(screen = Screen.Progress, typedPhrase = "", activeDeviceName = s.selected?.deviceName) }
    }

    fun canStart(): Boolean {
        val s = _ui.value
        return NativeBridge.available && s.analysis?.executable == true && s.probe != null &&
            s.probe.eligible && s.probeEpoch == s.usbEpoch && s.imageUri != null &&
            s.typedPhrase.trim() == s.probe.confirmationPhrase && !OperationRepository.isRunning
    }

    /** Hands the confirmed request to the foreground service. The native layer re-verifies the device identity. */
    fun startWrite() = guardedStart(OpKind.WRITE, null)

    /**
     * The battery gate for every operation that writes to the drive. It takes a FRESH reading from Android each time,
     * so a level that changed since the screen was drawn (or while the warning dialog was open) is what counts.
     * [confirmedLevel] is the level the user has just accepted in the warning dialog, if any.
     */
    private fun guardedStart(kind: OpKind, confirmedLevel: BatteryLevel?) {
        val s = _ui.value
        val ready = if (kind == OpKind.WRITE) canStart() else canStartCapacity()
        if (!ready) return
        val bytes = if (kind == OpKind.WRITE) s.analysis?.sizeBytes ?: 0L else s.probe?.capacityBytes ?: 0L
        val reading = batteryReader.read()
        _ui.update { it.copy(battery = reading) }
        val check = checkBeforeStart(reading, bytes, confirmedLevel)
        when (check.decision) {
            StartDecision.START -> { _ui.update { it.copy(batteryPrompt = null) }; if (kind == OpKind.WRITE) launchWrite() else launchCapacityTest() }
            StartDecision.ASK, StartDecision.BLOCK -> _ui.update { it.copy(batteryPrompt = BatteryPrompt(kind, check)) }
        }
    }

    /** The user accepted the low-battery warning. The battery is read again before anything starts. */
    fun confirmBatteryWarning() {
        val p = _ui.value.batteryPrompt ?: return
        _ui.update { it.copy(batteryPrompt = null) }
        if (p.check.decision == StartDecision.ASK) guardedStart(p.kind, p.check.verdict.level)
    }

    /** The user cancelled the warning, or acknowledged the block. Nothing was started. */
    fun dismissBatteryPrompt() = _ui.update { it.copy(batteryPrompt = null) }

    private fun launchWrite() {
        val s = _ui.value
        val probe = s.probe ?: return
        val analysis = s.analysis ?: return
        if (!canStart()) return
        val request = buildWriteRequest(
            fingerprint = probe.fingerprint, typedPhrase = s.typedPhrase.trim(), imageName = s.imageName ?: "image",
            imageSize = analysis.sizeBytes, method = analysis.method ?: return,
            verify = s.verify, bufferBytes = s.bufferMiB.toLong() shl 20, maxTransferBytes = s.maxTransferKiB.toLong() shl 10,
        )
        val i = Intent(ctx, WriteService::class.java).setAction(WriteService.ACTION_START)
            .putExtra(WriteService.EXTRA_IMAGE_URI, s.imageUri.toString())
            .putExtra(WriteService.EXTRA_IMAGE_NAME, s.imageName)
            .putExtra(WriteService.EXTRA_IMAGE_SIZE, analysis.sizeBytes)
            .putExtra(WriteService.EXTRA_DEVICE_NAME, s.selected?.deviceName)
            .putExtra(WriteService.EXTRA_FINGERPRINT, probe.fingerprint)
            .putExtra(WriteService.EXTRA_REQUEST_JSON, request)
        ContextCompat.startForegroundService(ctx, i)
        _ui.update { it.copy(screen = Screen.Progress, typedPhrase = "", activeDeviceName = s.selected?.deviceName) }
    }

    fun cancel() = OperationRepository.requestCancel()

    // ------------------------------------------------------------------ tools

    private val jvmCancel = AtomicBoolean(false)

    /** Stops whichever tool is running. Read-only tools change nothing, so cancelling is always safe. */
    fun cancelTool() {
        jvmCancel.set(true)
        if (NativeBridge.available && !OperationRepository.isRunning) NativeBridge.nativeCancel()
    }

    fun setChecksumExpected(s: String) = _ui.update { it.copy(checksumExpected = s) }
    fun setSpeedSize(mib: Int) = _ui.update { it.copy(speedSizeMiB = mib) }

    /** Why a read-only drive tool cannot start, or null. */
    fun driveToolBlocker(): String? {
        val s = _ui.value
        return driveToolBlockedReason(NativeBridge.available, s.selected != null, s.selected?.supported == true, OperationRepository.isRunning, s.toolBusy)
    }

    /**
     * Runs one read-only native call against the selected drive on a worker thread. [call] receives the open
     * USB transport and device description; [parse] turns its JSON into a result. Nothing here writes to the drive.
     */
    private fun <T> runDriveTool(
        read: (UiState) -> ToolRun<T>,
        write: (UiState, ToolRun<T>) -> UiState,
        call: (UsbHost.Opened, String, ProgressListener) -> String,
        parse: (String) -> EngineResult<T>,
    ) {
        val s0 = _ui.value
        val blocked = driveToolBlocker()
        if (blocked != null) { _ui.update { write(it, ToolRun(error = blocked)) }; return }
        val sel = s0.selected ?: return
        jvmCancel.set(false)
        NativeBridge.nativeClearCancel()
        _ui.update { write(it, ToolRun(running = true)).copy(toolBusy = true) }
        viewModelScope.launch {
            val result: EngineResult<T> = withContext(Dispatchers.IO) {
                val target = UsbHost.scan(usb).firstOrNull { it.device.deviceName == sel.deviceName }
                    as? UsbHost.Support.Supported ?: return@withContext EngineResult.Err(
                        EngineError("Disconnected", "The drive is no longer connected.", null, 0, false),
                    )
                try {
                    UsbHost.open(usb, target.storage).use { o ->
                        val listener = ProgressListener { _, done, total ->
                            _ui.update { st -> write(st, read(st).copy(running = true, done = done, total = total)) }
                        }
                        parse(call(o, UsbHost.deviceInfoJson(target.storage), listener))
                    }
                } catch (e: UsbHost.OpenFailure) {
                    EngineResult.Err(EngineError("Device", e.message ?: "cannot open the drive", null, 0, false))
                } catch (t: Throwable) {
                    EngineResult.Err(EngineError("Engine", "The tool stopped unexpectedly: ${t.javaClass.simpleName}: ${t.message}", null, 0, false))
                }
            }
            _ui.update {
                val run = when (result) {
                    is EngineResult.Ok -> ToolRun(result = result.value)
                    is EngineResult.Err -> ToolRun(error = toolErrorAdvice(result.error).let { adv -> if (result.error.cls == "Cancelled") adv else "${result.error.message}. $adv" })
                }
                write(it, run).copy(toolBusy = false)
            }
        }
    }

    fun inspectPartitions() = runDriveTool(
        read = { it.partitionRun }, write = { st, r -> st.copy(partitionRun = r) },
        call = { o, info, _ -> NativeBridge.nativeInspectMedia(o.transport(), info) },
        parse = ::parseMediaInspection,
    )

    fun startReadSpeed() = runDriveTool(
        read = { it.readSpeedRun }, write = { st, r -> st.copy(readSpeedRun = r) },
        call = { o, info, l ->
            val req = org.json.JSONObject().put("max_bytes", 256L shl 20).put("buffer_bytes", 1L shl 20)
                .put("max_transfer_bytes", _ui.value.maxTransferKiB.toLong() shl 10).toString()
            NativeBridge.nativeReadSpeed(o.transport(), info, req, l)
        },
        parse = ::parseReadSpeed,
    )

    /** Needs an analysed image that BootForge can write. Compares the drive with it; writes nothing. */
    fun startBootCheck() {
        val s = _ui.value
        val a = s.analysis
        val uri = s.imageUri
        if (a == null || uri == null || !a.executable || a.method == null) {
            _ui.update { it.copy(bootCheckRun = ToolRun(error = "Choose an image that BootForge can write first. The check compares the drive with that image.")) }
            return
        }
        runDriveTool(
            read = { it.bootCheckRun }, write = { st, r -> st.copy(bootCheckRun = r) },
            call = { o, info, l ->
                val fd = ctx.contentResolver.openFileDescriptor(uri, "r")?.detachFd()
                if (fd == null) {
                    org.json.JSONObject()
                        .put("ok", false).put("error", org.json.JSONObject().put("class", "Source").put("message", "Cannot open the selected image.")).toString()
                } else {
                    val req = org.json.JSONObject().put("method", a.method).put("buffer_bytes", 1L shl 20)
                        .put("max_transfer_bytes", _ui.value.maxTransferKiB.toLong() shl 10).toString()
                    NativeBridge.nativeVerifyMedia(o.transport(), info, fd, req, l)
                }
            },
            parse = ::parseBootMediaCheck,
        )
    }

    fun startChecksum(uri: Uri) {
        if (_ui.value.toolBusy) return
        jvmCancel.set(false)
        val cr = ctx.contentResolver
        _ui.update { it.copy(toolBusy = true, checksumRun = ToolRun(running = true), checksumFileName = null) }
        viewModelScope.launch {
            val (name, size, outcome) = withContext(Dispatchers.IO) {
                var name = "file"; var size = 0L
                cr.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE), null, null, null)?.use { c ->
                    if (c.moveToFirst()) { c.getString(0)?.let { name = it }; if (!c.isNull(1)) size = c.getLong(1) }
                }
                _ui.update { it.copy(checksumFileName = name, checksumRun = ToolRun(running = true, total = size)) }
                val stream = runCatching { cr.openInputStream(uri) }.getOrNull()
                val o = if (stream == null) ChecksumOutcome.Failed("The file could not be opened.", 0)
                else stream.use { computeChecksums(it, cancelled = { jvmCancel.get() }, onProgress = { d -> _ui.update { st -> st.copy(checksumRun = ToolRun(running = true, done = d, total = size)) } }) }
                Triple(name, size, o)
            }
            _ui.update {
                val run = when (outcome) {
                    is ChecksumOutcome.Done -> ToolRun(result = outcome, done = outcome.bytes, total = outcome.bytes)
                    is ChecksumOutcome.Cancelled -> ToolRun(error = "Cancelled after ${formatSize(outcome.bytesRead)}. No checksum was calculated.")
                    is ChecksumOutcome.Failed -> ToolRun(error = outcome.message)
                }
                it.copy(toolBusy = false, checksumRun = run, checksumFileName = name)
            }
        }
    }

    fun pickSpeedFolder(uri: Uri) {
        // Keep access for this session only; nothing is stored across restarts.
        _ui.update { it.copy(speedFolderUri = uri, speedFolderName = uri.lastPathSegment, writeSpeedRun = ToolRun()) }
    }

    fun startWriteSpeed() {
        val s = _ui.value
        val folder = s.speedFolderUri
        if (folder == null) { _ui.update { it.copy(writeSpeedRun = ToolRun(error = "Choose a folder on the drive first.")) }; return }
        if (s.toolBusy || OperationRepository.isRunning) return
        jvmCancel.set(false)
        val total = s.speedSizeMiB.toLong() shl 20
        _ui.update { it.copy(toolBusy = true, writeSpeedRun = ToolRun(running = true, total = total)) }
        viewModelScope.launch {
            val outcome = withContext(Dispatchers.IO) {
                runWriteSpeedTest(
                    SafSpeedTarget(ctx.contentResolver, folder), total,
                    cancelled = { jvmCancel.get() },
                    onProgress = { d, t -> _ui.update { st -> st.copy(writeSpeedRun = ToolRun(running = true, done = d, total = t)) } },
                )
            }
            _ui.update { it.copy(toolBusy = false, writeSpeedRun = ToolRun(result = outcome)) }
        }
    }

    fun finishOperation() {
        OperationRepository.reset()
        _ui.update { it.copy(screen = Screen.Dashboard, probe = null, typedPhrase = "") }
        refreshDevices()
    }
}
