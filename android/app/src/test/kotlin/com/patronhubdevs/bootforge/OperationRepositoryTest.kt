package com.patronhubdevs.bootforge

import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test

private class MemStore(var data: String? = null, var failSaves: Boolean = false) : OperationStore {
    var saves = 0
    override fun load() = data
    override fun save(json: String): Boolean { saves++; if (failSaves) return false; data = json; return true }
    override fun clear(): Boolean { data = null; return true }
}

private class RecordingSink : CancelSink {
    val events = mutableListOf<String>()
    override fun clear() { events += "clear" }
    override fun cancel() { events += "cancel" }
}

class OperationRepositoryTest {
    private val sink = RecordingSink()
    private var now = 1_000L

    @Before fun setUp() { OperationRepository.uninstallForTest(); OperationRepository.cancelSink = sink; OperationRepository.clock = { now } }
    @After fun tearDown() = OperationRepository.uninstallForTest()

    private fun outcome(verified: Boolean, performed: Boolean) = WriteOutcome(
        imageBytes = 10, sha256 = "ab", verified = verified, verificationPerformed = performed, seconds = 1.0,
        mibPerSecond = 1.0, bufferBytes = 1, syncCacheSupported = true, bootTested = false, log = emptyList(),
    )

    @Test fun beginPersistsDurablyBeforeAuthorisingTheWrite() {
        val st = MemStore(); OperationRepository.install(st)
        assertEquals(BeginResult.STARTED, OperationRepository.begin("a.iso", 10, "usb:1", "fp"))
        assertTrue(st.data!!.contains("RUNNING"))
        assertEquals(OpStatus.RUNNING, OperationRepository.state.value.status)
    }

    @Test fun persistenceFailureRefusesToStartAndLeavesNothingRunning() {
        val st = MemStore(failSaves = true); OperationRepository.install(st)
        assertEquals(BeginResult.PERSIST_FAILED, OperationRepository.begin("a.iso", 10, "usb:1", "fp"))
        assertFalse(OperationRepository.isRunning)
        assertTrue(sink.events.isEmpty())
    }

    @Test fun beginWithoutAnInstalledStoreIsRefused() {
        assertEquals(BeginResult.PERSIST_FAILED, OperationRepository.begin("a.iso", 10, "usb:1", "fp"))
    }

    @Test fun onlyOneOperationAtATime() {
        OperationRepository.install(MemStore())
        assertEquals(BeginResult.STARTED, OperationRepository.begin("a", 1, "d", "f"))
        assertEquals(BeginResult.BUSY, OperationRepository.begin("b", 1, "d", "f"))
    }

    @Test fun staleCancelIsClearedBeforeOperationBecomesCancellableAndCancelAfterIsForwarded() {
        OperationRepository.install(MemStore())
        OperationRepository.requestCancel()              // not running: ignored, cannot poison the next run
        assertTrue(sink.events.isEmpty())
        OperationRepository.begin("a", 1, "d", "f")
        assertEquals(listOf("clear"), sink.events)       // cleared before RUNNING
        OperationRepository.requestCancel()              // immediately after start: forwarded, native remembers it
        assertEquals(listOf("clear", "cancel"), sink.events)
    }

    @Test fun runningRecordBecomesInterruptedAfterProcessDeathAndIsNeverResumed() {
        val st = MemStore(); OperationRepository.install(st)
        OperationRepository.begin("a.iso", 100, "usb:1", "fp-1")
        now += 5_000; OperationRepository.progress(1, 40, 100)  // persisted (>=2s since last)
        OperationRepository.uninstallForTest()                   // process dies
        OperationRepository.install(st)                          // next launch
        val s = OperationRepository.state.value
        assertEquals(OpStatus.INTERRUPTED, s.status)
        assertEquals("fp-1", s.deviceFingerprint)
        assertEquals(40L, s.doneBytes)
        assertTrue(s.message.contains("partially overwritten"))
        assertFalse(OperationRepository.isRunning)
        assertEquals(OpStatus.INTERRUPTED, org.json.JSONObject(st.data!!).getString("status").let(OpStatus::valueOf))
    }

    @Test fun unreadableRecordIsTreatedAsInterruptedNotDiscarded() {
        OperationRepository.install(MemStore("{not json"))
        assertEquals(OpStatus.INTERRUPTED, OperationRepository.state.value.status)
    }

    @Test fun skippedVerificationIsLabelledUnverified() {
        OperationRepository.install(MemStore()); OperationRepository.begin("a", 10, "d", "f")
        OperationRepository.finish(EngineResult.Ok(outcome(verified = false, performed = false)))
        assertEquals("UNVERIFIED", OperationRepository.state.value.verifiedLabel)
        assertTrue(OperationRepository.state.value.message.contains("UNVERIFIED"))
    }

    @Test fun verifiedAndFailedVerificationAreDistinct() {
        OperationRepository.install(MemStore()); OperationRepository.begin("a", 10, "d", "f")
        OperationRepository.finish(EngineResult.Ok(outcome(verified = true, performed = true)))
        assertEquals("VERIFIED", OperationRepository.state.value.verifiedLabel)
        OperationRepository.reset(); OperationRepository.begin("a", 10, "d", "f")
        OperationRepository.finish(EngineResult.Ok(outcome(verified = false, performed = true)))
        assertEquals("VERIFICATION FAILED", OperationRepository.state.value.verifiedLabel)
    }

    @Test fun cancelledEngineResultBecomesCancelledState() {
        OperationRepository.install(MemStore()); OperationRepository.begin("a", 10, "d", "f")
        OperationRepository.finish(EngineResult.Err(EngineError("Cancelled", "cancelled", "r", 4096, true)))
        assertEquals(OpStatus.CANCELLED, OperationRepository.state.value.status)
        assertNull(OperationRepository.state.value.outcome)
    }

    @Test fun extractionOutcomeParsesAndHasNoWholeImageHash() {
        val json = """{"ok":true,"method":"IsoExtract","image_bytes":2250752,"sha256":null,"verified":true,
            "verification_performed":true,"files":306,"directories":4,"files_verified":306,"bytes_copied":425380,
            "source_filesystem":"UDF","volume_label":"BFTEST","seconds":0.5,"mib_per_s":3.0,"uefi_only":true,
            "boot_tested":false,"log":[]}"""
        val o = (parseWriteOutcome(json) as EngineResult.Ok).value
        assertTrue(o.isExtraction); assertNull(o.sha256); assertEquals(306L, o.filesVerified)
        assertEquals("UDF", o.sourceFilesystem); assertTrue(o.uefiOnly); assertFalse(o.bootTested)
        val st = MemStore(); OperationRepository.install(st)
        OperationRepository.begin("w.iso", 10, "usb:1", "fp")
        OperationRepository.finish(EngineResult.Ok(o))
        assertEquals("VERIFIED", OperationRepository.state.value.verifiedLabel)
        assertTrue(OperationRepository.state.value.message.contains("306 files"))
        val raw = """{"ok":true,"image_bytes":10,"sha256":"ab","verified":false,"verification_performed":false,"seconds":1.0,"mib_per_s":1.0,"buffer_bytes":1,"log":[]}"""
        val r = (parseWriteOutcome(raw) as EngineResult.Ok).value
        assertEquals("RawWrite", r.method); assertFalse(r.isExtraction)
    }
}
