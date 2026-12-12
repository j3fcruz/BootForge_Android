package com.patronhubdevs.bootforge

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.hardware.usb.UsbManager
import android.net.Uri
import android.os.Build
import android.os.IBinder
import android.os.PowerManager

/**
 * Foreground service that owns the long-running write. START_NOT_STICKY: the
 * system must never silently restart a destructive operation.
 */
class WriteService : Service() {
    companion object {
        const val ACTION_START = "com.patronhubdevs.bootforge.START_WRITE"
        const val ACTION_START_CAPACITY = "com.patronhubdevs.bootforge.START_CAPACITY_TEST"
        const val ACTION_CANCEL = "com.patronhubdevs.bootforge.CANCEL_WRITE"
        const val EXTRA_IMAGE_URI = "image_uri"
        const val EXTRA_IMAGE_NAME = "image_name"
        const val EXTRA_IMAGE_SIZE = "image_size"
        const val EXTRA_DEVICE_NAME = "device_name"
        const val EXTRA_FINGERPRINT = "fingerprint"
        const val EXTRA_REQUEST_JSON = "request_json"
        private const val CHANNEL = "media_creation"
        private const val NOTIF_ID = 1001
    }

    private var worker: Thread? = null
    private var wakeLock: PowerManager.WakeLock? = null

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        OperationRepository.init(this)
        when (intent?.action) {
            ACTION_CANCEL -> {
                OperationRepository.requestCancel()
                // A cancel intent can be delivered to a fresh service instance; it must not linger.
                if (worker?.isAlive != true && !OperationRepository.isRunning) stopSelf()
            }
            ACTION_START -> startWrite(intent)
            ACTION_START_CAPACITY -> startCapacityTest(intent)
        }
        return START_NOT_STICKY
    }

    private fun startWrite(intent: Intent) {
        // A write is already running: ignore the duplicate request. Re-entering the foreground, or stopping the
        // service, would take the running write's foreground protection away. (The running service is already in
        // the foreground, so the startForegroundService() obligation of this call is already met.)
        if (worker?.isAlive == true) return
        // startForegroundService() obliges us to call startForeground() promptly, even on refusal.
        enterForeground()
        if (!NativeBridge.available) {
            return refuse("The BootForge engine is unavailable (${NativeBridge.loadError}). Nothing was written.")
        }
        val imageUri = intent.getStringExtra(EXTRA_IMAGE_URI)?.let(Uri::parse)
        val imageName = intent.getStringExtra(EXTRA_IMAGE_NAME)
        val deviceName = intent.getStringExtra(EXTRA_DEVICE_NAME)
        val fingerprint = intent.getStringExtra(EXTRA_FINGERPRINT)
        val request = intent.getStringExtra(EXTRA_REQUEST_JSON)
        if (imageUri == null || imageName == null || deviceName == null || fingerprint == null || request == null) {
            return refuse("The request was incomplete. Nothing was written.")
        }
        when (OperationRepository.begin(imageName, intent.getLongExtra(EXTRA_IMAGE_SIZE, 0), deviceName, fingerprint)) {
            BeginResult.STARTED -> Unit
            BeginResult.BUSY -> return refuse("Another operation is already running.")
            BeginResult.PERSIST_FAILED ->
                return refuse("Could not durably record the operation, so no write was started. Nothing was written.")
        }
        val pm = getSystemService(Context.POWER_SERVICE) as PowerManager
        wakeLock = pm.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "bootforge:write").apply { acquire(6 * 60 * 60 * 1000L) }
        worker = Thread({ runWrite(imageUri, deviceName, request) }, "bootforge-write").also { it.start() }
    }

    private fun startCapacityTest(intent: Intent) {
        // Same rule as a write: a duplicate request must not disturb the running operation.
        if (worker?.isAlive == true) return
        enterForeground()
        if (!NativeBridge.available) {
            return refuse("The BootForge engine is unavailable (${NativeBridge.loadError}). Nothing was written.")
        }
        val deviceName = intent.getStringExtra(EXTRA_DEVICE_NAME)
        val fingerprint = intent.getStringExtra(EXTRA_FINGERPRINT)
        val request = intent.getStringExtra(EXTRA_REQUEST_JSON)
        if (deviceName == null || fingerprint == null || request == null) {
            return refuse("The request was incomplete. Nothing was written.")
        }
        when (OperationRepository.begin("capacity test", intent.getLongExtra(EXTRA_IMAGE_SIZE, 0), deviceName, fingerprint, OpKind.CAPACITY_TEST)) {
            BeginResult.STARTED -> Unit
            BeginResult.BUSY -> return refuse("Another operation is already running.")
            BeginResult.PERSIST_FAILED ->
                return refuse("Could not durably record the operation, so the test was not started. Nothing was written.")
        }
        val pm = getSystemService(Context.POWER_SERVICE) as PowerManager
        wakeLock = pm.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "bootforge:capacity").apply { acquire(6 * 60 * 60 * 1000L) }
        worker = Thread({ runCapacityTest(deviceName, request) }, "bootforge-capacity").also { it.start() }
    }

    /** Aborts before any destructive step: surfaces the reason and leaves the foreground state. */
    private fun refuse(message: String) {
        val writeInProgress = worker?.isAlive == true || OperationRepository.isRunning
        if (!writeInProgress) OperationRepository.fail(message)
        if (!refusalMayStopService(writeInProgress)) return
        stopForeground(STOP_FOREGROUND_DETACH)
        notifyFinal()
        stopSelf()
    }

    private fun runWrite(imageUri: Uri, deviceName: String, request: String) {
        var opened: UsbHost.Opened? = null
        try {
            val usb = getSystemService(Context.USB_SERVICE) as UsbManager
            val target = UsbHost.scan(usb).firstOrNull { it.device.deviceName == deviceName } as? UsbHost.Support.Supported
                ?: return OperationRepository.fail("The selected USB drive is no longer connected. Nothing was written.")
            opened = UsbHost.open(usb, target.storage)
            val transport = opened.transport()
            val deviceInfo = UsbHost.deviceInfoJson(target.storage)
            var lastNotify = 0L
            val listener = ProgressListener { phase, done, total ->
                OperationRepository.progress(phase, done, total)
                val now = System.currentTimeMillis()
                if (now - lastNotify > 1000 || phase == 4) {
                    lastNotify = now
                    notifyProgress(phase, done, total)
                }
            }
            // Detach as late as possible: from here the native call owns the descriptor and closes it on every path.
            val fd = contentResolver.openFileDescriptor(imageUri, "r")?.detachFd()
                ?: return OperationRepository.fail("Cannot open the selected image. Nothing was written.")
            val json = NativeBridge.nativeWriteImage(transport, deviceInfo, fd, request, listener)
            OperationRepository.finish(parseWriteOutcome(json))
        } catch (e: UsbHost.OpenFailure) {
            OperationRepository.fail("${e.message}. Nothing was written.")
        } catch (t: Throwable) {
            OperationRepository.fail("Unexpected failure: ${t.javaClass.simpleName}: ${t.message}. Treat the drive as unusable if writing had started.")
        } finally {
            opened?.close()
            wakeLock?.let { if (it.isHeld) it.release() }
            stopForeground(STOP_FOREGROUND_DETACH)
            notifyFinal()
            stopSelf()
        }
    }

    private fun runCapacityTest(deviceName: String, request: String) {
        var opened: UsbHost.Opened? = null
        try {
            val usb = getSystemService(Context.USB_SERVICE) as UsbManager
            val target = UsbHost.scan(usb).firstOrNull { it.device.deviceName == deviceName } as? UsbHost.Support.Supported
                ?: return OperationRepository.fail("The selected USB drive is no longer connected. Nothing was written.")
            opened = UsbHost.open(usb, target.storage)
            val transport = opened.transport()
            val deviceInfo = UsbHost.deviceInfoJson(target.storage)
            var lastNotify = 0L
            val listener = ProgressListener { phase, done, total ->
                OperationRepository.progress(phase, done, total)
                val now = System.currentTimeMillis()
                if (now - lastNotify > 1000 || phase == 4) {
                    lastNotify = now
                    notifyProgress(phase, done, total)
                }
            }
            val json = NativeBridge.nativeCapacityTest(transport, deviceInfo, request, listener)
            OperationRepository.finishCapacity(parseCapacityOutcome(json))
        } catch (e: UsbHost.OpenFailure) {
            OperationRepository.fail("${e.message}. Nothing was written.")
        } catch (t: Throwable) {
            OperationRepository.fail("Unexpected failure: ${t.javaClass.simpleName}: ${t.message}. The test did not finish; the drive may hold test data.")
        } finally {
            opened?.close()
            wakeLock?.let { if (it.isHeld) it.release() }
            stopForeground(STOP_FOREGROUND_DETACH)
            notifyFinal()
            stopSelf()
        }
    }

    private fun channel(): String {
        val nm = getSystemService(NotificationManager::class.java)
        if (nm.getNotificationChannel(CHANNEL) == null) {
            nm.createNotificationChannel(NotificationChannel(CHANNEL, getString(R.string.notif_channel), NotificationManager.IMPORTANCE_LOW))
        }
        return CHANNEL
    }

    private fun builder(): Notification.Builder {
        val open = PendingIntent.getActivity(this, 0, Intent(this, MainActivity::class.java), PendingIntent.FLAG_IMMUTABLE)
        return Notification.Builder(this, channel())
            .setSmallIcon(android.R.drawable.stat_sys_upload)
            .setContentTitle("BootForge")
            .setContentIntent(open)
            .setOnlyAlertOnce(true)
    }

    private fun enterForeground() {
        val cancel = PendingIntent.getService(
            this, 1, Intent(this, WriteService::class.java).setAction(ACTION_CANCEL), PendingIntent.FLAG_IMMUTABLE,
        )
        val n = builder().setContentText("Preparing…").setOngoing(true)
            .addAction(Notification.Action.Builder(null, "Cancel", cancel).build()).build()
        if (Build.VERSION.SDK_INT >= 29) {
            startForeground(NOTIF_ID, n, ServiceInfo.FOREGROUND_SERVICE_TYPE_CONNECTED_DEVICE)
        } else {
            startForeground(NOTIF_ID, n)
        }
    }

    private fun notifyProgress(phase: Int, done: Long, total: Long) {
        val label = if (OperationRepository.state.value.kind == OpKind.CAPACITY_TEST) capacityPhaseLabel(phase)
        else when (phase) { 1 -> "Writing"; 2 -> "Flushing"; 3 -> "Verifying"; else -> "Working" }
        val pct = if (total > 0) (done * 100 / total).toInt() else 0
        val n = builder().setContentText("$label… $pct%").setOngoing(true).setProgress(100, pct, false).build()
        getSystemService(NotificationManager::class.java).notify(NOTIF_ID, n)
    }

    private fun notifyFinal() {
        val s = OperationRepository.state.value
        val n = builder().setContentText(s.message).setOngoing(false).setAutoCancel(true).build()
        getSystemService(NotificationManager::class.java).notify(NOTIF_ID, n)
    }
}
