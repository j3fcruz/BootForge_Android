package com.patronhubdevs.bootforge

import android.content.Context
import androidx.test.core.app.ApplicationProvider
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test

/**
 * Runs on a device/emulator (connectedDebugAndroidTest). NOT executed by the author's build
 * environment: it needs Android. Covers the real SharedPreferences store and crash recovery.
 */
class OperationPersistenceInstrumentedTest {
    private val ctx: Context = ApplicationProvider.getApplicationContext()
    private val noCancel = object : CancelSink { override fun clear() {}; override fun cancel() {} }

    @Before fun setUp() {
        OperationRepository.uninstallForTest()
        PrefsOperationStore(ctx).clear()
        OperationRepository.cancelSink = noCancel
    }

    @After fun tearDown() {
        OperationRepository.uninstallForTest()
        PrefsOperationStore(ctx).clear()
    }

    @Test fun runningRecordSurvivesProcessDeathAsInterruptedAndIsNeverResumed() {
        OperationRepository.install(PrefsOperationStore(ctx))
        assertEquals(BeginResult.STARTED, OperationRepository.begin("a.iso", 100, "usb:1-2", "fp"))
        OperationRepository.progress(1, 40, 100)
        // Simulate process death: drop all in-memory state, keep the disk record, start "fresh".
        OperationRepository.uninstallForTest()
        OperationRepository.cancelSink = noCancel
        OperationRepository.install(PrefsOperationStore(ctx))
        val s = OperationRepository.state.value
        assertEquals(OpStatus.INTERRUPTED, s.status)
        assertTrue(s.message.contains("must not be used as boot media"))
        assertEquals(false, OperationRepository.isRunning)
        // the interrupted record is itself durable (a second restart does not turn it back into RUNNING)
        OperationRepository.uninstallForTest()
        OperationRepository.cancelSink = noCancel
        OperationRepository.install(PrefsOperationStore(ctx))
        assertEquals(OpStatus.INTERRUPTED, OperationRepository.state.value.status)
    }

    @Test fun corruptRecordIsReportedAsInterruptedNeverSilentlyDiscarded() {
        ctx.getSharedPreferences("bootforge_operation", Context.MODE_PRIVATE).edit().putString("op", "{not json").commit()
        OperationRepository.install(PrefsOperationStore(ctx))
        assertEquals(OpStatus.INTERRUPTED, OperationRepository.state.value.status)
    }

    @Test fun beginIsRefusedWhileAnotherOperationIsRunning() {
        OperationRepository.install(PrefsOperationStore(ctx))
        assertEquals(BeginResult.STARTED, OperationRepository.begin("a", 1, "d", "f"))
        assertEquals(BeginResult.BUSY, OperationRepository.begin("b", 1, "d", "f"))
    }
}
