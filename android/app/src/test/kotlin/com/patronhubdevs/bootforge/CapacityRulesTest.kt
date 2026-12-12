package com.patronhubdevs.bootforge

import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test

private class CapStore(var data: String? = null) : OperationStore {
    override fun load() = data
    override fun save(json: String): Boolean { data = json; return true }
    override fun clear(): Boolean { data = null; return true }
}

private class CapSink : CancelSink {
    override fun clear() {}
    override fun cancel() {}
}

class CapacityRulesTest {
    private val GiB = 1L shl 30
    private val MiB = 1L shl 20

    @Before fun setUp() { OperationRepository.uninstallForTest(); OperationRepository.cancelSink = CapSink() }
    @After fun tearDown() = OperationRepository.uninstallForTest()

    private fun outcome(
        verdict: String, mode: String = "FULL", failure: String? = null, real: Long? = null, min: Long? = null, max: Long? = null,
        reported: Long = 64 * GiB, tested: Long = 64 * GiB,
    ) = CapacityOutcome(
        mode = mode, verdict = verdict, failure = failure, reportedBytes = reported, blockSize = 512, bytesTested = tested,
        firstBadLba = real?.let { it / 512 }, realBytes = real, realBytesMin = min, realBytesMax = max,
        writeMiBPerSecond = 12.0, readMiBPerSecond = 30.0, seconds = 10.0, indicators = emptyList(), log = emptyList(),
    )

    @Test fun parsesAFullMismatchResult() {
        val json = """{"ok":true,"kind":"CAPACITY_TEST","mode":"FULL","verdict":"CAPACITY_MISMATCH","failure":"ADDRESS_WRAP",
            "reported_bytes":68719476736,"block_size":512,"bytes_tested":68719476736,"first_bad_lba":31457280,"real_bytes":16106127360,
            "real_bytes_min":null,"real_bytes_max":null,"write_mib_per_s":11.5,"read_mib_per_s":28.0,"seconds":1200.5,
            "indicators":["no serial"],"log":["a"]}"""
        val r = parseCapacityOutcome(json) as EngineResult.Ok
        assertEquals("CAPACITY_MISMATCH", r.value.verdict)
        assertEquals("ADDRESS_WRAP", r.value.failure)
        assertEquals(16106127360L, r.value.realBytes)
        assertNull(r.value.realBytesMin)
        assertEquals(listOf("no serial"), r.value.indicators)
    }

    @Test fun parsesAQuickRangeAndACleanResult() {
        val q = parseCapacityOutcome("""{"ok":true,"mode":"QUICK","verdict":"CAPACITY_MISMATCH","failure":"NOT_STORED","reported_bytes":100,"block_size":512,
            "bytes_tested":10,"first_bad_lba":5,"real_bytes":null,"real_bytes_min":40,"real_bytes_max":60,"write_mib_per_s":1.0,"read_mib_per_s":1.0,"seconds":1.0}""") as EngineResult.Ok
        assertNull(q.value.realBytes); assertEquals(40L, q.value.realBytesMin); assertEquals(60L, q.value.realBytesMax)
        val c = parseCapacityOutcome("""{"ok":true,"mode":"FULL","verdict":"VERIFIED_FULL","failure":null,"reported_bytes":100,"block_size":512,"bytes_tested":100,
            "first_bad_lba":null,"real_bytes":null,"real_bytes_min":null,"real_bytes_max":null,"write_mib_per_s":1.0,"read_mib_per_s":1.0,"seconds":1.0}""") as EngineResult.Ok
        assertNull(c.value.failure); assertNull(c.value.firstBadLba)
    }

    @Test fun anEngineErrorIsAnErrorNotAVerdict() {
        val r = parseCapacityOutcome("""{"ok":false,"error":{"class":"Preflight","message":"no","recovery":"x","bytes_written":0,"target_modified":false}}""")
        assertTrue(r is EngineResult.Err)
    }

    @Test fun probeCarriesCapacityEligibilityAndIndicators() {
        val j = """{"ok":true,"eligible":false,"ineligible_reason":"no serial","write_protected":false,
            "capacity_test_eligible":true,"capacity_test_reason":null,"indicators":["The drive reports no serial number."],
            "identity":{"path":"usb:1","vendor":"","model":"","serial":null,"vendor_id":1,"product_id":2,"capacity_bytes":1000,"logical_block_size":512,"connection":"Usb","removable":true,"is_system":false},
            "fingerprint":"fp","confirmation_phrase":"ERASE usb:1","sync_cache_supported":true,"log":[]}"""
        val p = (parseDeviceProbe(j) as EngineResult.Ok).value
        assertFalse(p.eligible)
        assertTrue("a drive without a serial can still be capacity-tested", p.capacityTestEligible)
        assertEquals(1, p.indicators.size)
        // An older native library that sends neither field must not make the test look available.
        val old = (parseDeviceProbe(j.replace("\"capacity_test_eligible\":true,", "").replace("\"indicators\":[\"The drive reports no serial number.\"],", "")) as EngineResult.Ok).value
        assertFalse(old.capacityTestEligible); assertTrue(old.indicators.isEmpty())
    }

    @Test fun requestCarriesTheModeAndTheConfirmation() {
        val j = org.json.JSONObject(buildCapacityRequest("fp", "ERASE usb:1", "FULL", 1 shl 20, 262144))
        assertEquals("fp", j.getString("expected_fingerprint")); assertEquals("ERASE usb:1", j.getString("typed_phrase")); assertEquals("FULL", j.getString("mode"))
    }

    @Test fun aQuickResultIsNeverWordedAsAProof() {
        val o = outcome("NO_PROBLEM_IN_SAMPLE", mode = "QUICK", tested = 256 * MiB)
        val text = capacityExplanation(o).lowercase()
        assertTrue(text.contains("some counterfeit drives pass"))
        assertFalse(text.contains("verified"))
        assertFalse(capacitySummaryLine(o).lowercase().contains("verified"))
        assertTrue(capacitySummaryLine(o).contains("not a proof"))
    }

    @Test fun aFullCleanResultSaysItDoesNotProveTheBrand() {
        val o = outcome("VERIFIED_FULL")
        assertTrue(capacityExplanation(o).contains("does not prove the brand is genuine"))
        assertEquals("Capacity verified", capacityVerdictOf(o)!!.title)
    }

    @Test fun aMismatchStatesTheRealSizeOrTheRangeAndWarnsThatAGenuineDriveCanLookTheSame() {
        val full = capacityExplanation(outcome("CAPACITY_MISMATCH", failure = "ADDRESS_WRAP", real = 16 * GiB))
        assertTrue(full.contains("64.0 GiB")); assertTrue(full.contains("about 16.0 GiB"))
        assertTrue(full.contains("on top of data at the start"))
        assertTrue(full.contains("a failing genuine drive can look the same"))
        val q = capacityExplanation(outcome("CAPACITY_MISMATCH", mode = "QUICK", failure = "NOT_STORED", min = 10 * GiB, max = 20 * GiB))
        assertTrue(q.contains("between 10.0 GiB and 20.0 GiB")); assertTrue(q.contains("thrown away"))
    }

    @Test fun anUnknownVerdictIsNotTrusted() {
        assertNull(capacityVerdictOf(outcome("SOMETHING_NEW")))
        assertTrue(capacityExplanation(outcome("SOMETHING_NEW")).contains("Do not rely"))
    }

    @Test fun estimatesAreScaledByModeAndNeverZero() {
        // 64 GiB full: 2 * 65536 MiB / 10 MiB/s
        assertEquals(13108L, capacityEstimateSeconds(CAPACITY_FULL, 64 * GiB))
        // quick is capped at 256 MiB each way: 2 * 256 / 10
        assertEquals(52L, capacityEstimateSeconds(CAPACITY_QUICK, 64 * GiB))
        // a drive smaller than the sample is tested whole
        assertEquals(capacityTestBytes(CAPACITY_QUICK, 100 * MiB), 100 * MiB)
        assertTrue(capacityEstimateSeconds(CAPACITY_FULL, 512) >= 1)
        assertEquals(52L, capacityEstimateSeconds(CAPACITY_QUICK, 64 * GiB, mibPerSecond = 0.0))
        assertTrue(capacityEstimateText(CAPACITY_FULL, 64 * GiB).contains("hours"))
        assertTrue(capacityEstimateText(CAPACITY_QUICK, 64 * GiB).startsWith("Estimated about 52 seconds"))
    }

    @Test fun blockedReasonsFollowThePrerequisitesInOrder() {
        assertNotNull(capacityBlockedReason(false, true, true, null, false))
        assertEquals("Another operation is running.", capacityBlockedReason(true, true, true, null, true))
        assertTrue(capacityBlockedReason(true, false, false, null, false)!!.contains("Select the drive"))
        assertEquals("system disk", capacityBlockedReason(true, true, false, "system disk", false))
        assertNull(capacityBlockedReason(true, true, true, null, false))
    }

    @Test fun aCapacityRecordSurvivesRestartAndIsMarkedInterruptedWithItsOwnGuidance() {
        val st = CapStore(); OperationRepository.install(st)
        assertEquals(BeginResult.STARTED, OperationRepository.begin("capacity test", 1000, "usb:1", "fp", OpKind.CAPACITY_TEST))
        assertTrue(st.data!!.contains("CAPACITY_TEST"))
        OperationRepository.uninstallForTest(); OperationRepository.cancelSink = CapSink()
        OperationRepository.install(st)
        val s = OperationRepository.state.value
        assertEquals(OpStatus.INTERRUPTED, s.status); assertEquals(OpKind.CAPACITY_TEST, s.kind)
        assertTrue(s.message.contains("capacity test"))
        assertTrue("it must not claim an image write was interrupted", !s.message.contains("write the image again from the start"))
        assertNull("a capacity record is never a write completion", completionOf(s))
    }

    @Test fun recordsFromOlderVersionsAreWrites() {
        val st = CapStore("""{"status":"SUCCEEDED","imageName":"a.iso","imageSize":10,"devicePath":"usb:1","fingerprint":"fp","startedAt":1,"message":"m","phase":4,"doneBytes":10,"totalBytes":10}""")
        OperationRepository.install(st)
        assertEquals(OpKind.WRITE, OperationRepository.state.value.kind)
    }

    @Test fun finishingACapacityTestStoresTheOutcomeNotAWriteOutcome() {
        val st = CapStore(); OperationRepository.install(st)
        OperationRepository.begin("capacity test", 1000, "usb:1", "fp", OpKind.CAPACITY_TEST)
        OperationRepository.finishCapacity(EngineResult.Ok(outcome("CAPACITY_MISMATCH", failure = "NOT_STORED", real = 8 * GiB)))
        val s = OperationRepository.state.value
        assertEquals(OpStatus.SUCCEEDED, s.status); assertNull(s.outcome); assertNotNull(s.capacity)
        assertTrue(s.message.startsWith("Capacity mismatch"))
        assertNull(completionOf(s))
    }

    @Test fun aCancelledOrFailedCapacityTestIsNeverAVerdict() {
        val st = CapStore(); OperationRepository.install(st)
        OperationRepository.begin("capacity test", 1000, "usb:1", "fp", OpKind.CAPACITY_TEST)
        OperationRepository.finishCapacity(EngineResult.Err(EngineError("Cancelled", "cancelled", "r", 0, true)))
        assertEquals(OpStatus.CANCELLED, OperationRepository.state.value.status)
        assertNull(OperationRepository.state.value.capacity)
    }

    @Test fun diagnosticReportNamesTheCapacityResultWithoutTheSerial() {
        val st = CapStore(); OperationRepository.install(st)
        OperationRepository.begin("capacity test", 1000, "usb:1", "fp", OpKind.CAPACITY_TEST)
        OperationRepository.finishCapacity(EngineResult.Ok(outcome("CAPACITY_MISMATCH", failure = "NOT_STORED", real = 8 * GiB)))
        val rep = buildDiagnosticReport(ReportInput("0.7.0", "17", 34, "0.7.0", OperationRepository.state.value, null, null, emptyList()))
        assertTrue(rep.contains("Kind: CAPACITY_TEST")); assertTrue(rep.contains("Verdict: CAPACITY_MISMATCH"))
    }

    @Test fun driveStateTextNeverSuggestsFormattingFixesAFalseSize() {
        assertTrue(capacityDriveState(outcome("CAPACITY_MISMATCH")).contains("cannot be repaired by formatting"))
        assertTrue(capacityDriveState(outcome("VERIFIED_FULL")).contains("no partition table"))
        assertTrue(capacityDriveState(null).contains("Erased"))
    }
}
