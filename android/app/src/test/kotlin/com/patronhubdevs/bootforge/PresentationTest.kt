package com.patronhubdevs.bootforge

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class PresentationTest {
    private fun outcome(verified: Boolean, performed: Boolean, log: List<String> = emptyList()) = WriteOutcome(
        imageBytes = 10, sha256 = null, verified = verified, verificationPerformed = performed, seconds = 1.0,
        mibPerSecond = 1.0, bufferBytes = 1, syncCacheSupported = true, bootTested = false, log = log,
    )

    private fun st(status: OpStatus, o: WriteOutcome? = null, e: EngineError? = null, done: Long = 0) =
        OperationState(status = status, outcome = o, error = e, doneBytes = done, totalBytes = 100, imageName = "secret-image.iso")

    // ---- completion outcomes -------------------------------------------------------------------

    @Test fun everyFinishedStateMapsToExactlyOneDistinctOutcome() {
        assertNull(completionOf(OperationState()))
        assertNull(completionOf(st(OpStatus.RUNNING)))
        assertEquals(Completion.WRITTEN_AND_VERIFIED, completionOf(st(OpStatus.SUCCEEDED, outcome(true, true))))
        assertEquals(Completion.WRITTEN_VERIFICATION_UNAVAILABLE, completionOf(st(OpStatus.SUCCEEDED, outcome(false, false))))
        assertEquals(Completion.VERIFICATION_FAILED, completionOf(st(OpStatus.SUCCEEDED, outcome(false, true))))
        assertEquals(Completion.FAILED, completionOf(st(OpStatus.FAILED)))
        assertEquals(Completion.INTERRUPTED, completionOf(st(OpStatus.INTERRUPTED)))
        assertEquals(Completion.CANCELLED, completionOf(st(OpStatus.CANCELLED)))
    }

    @Test fun onlyAVerifiedWriteIsGood() {
        Completion.values().forEach { assertEquals(it == Completion.WRITTEN_AND_VERIFIED, it.isGood) }
    }

    @Test fun successWithoutOutcomeIsNotTrusted() {
        assertEquals(Completion.FAILED, completionOf(st(OpStatus.SUCCEEDED, null)))
    }

    @Test fun explanationStatesDriveStateForEveryOutcome() {
        val cases = listOf(
            st(OpStatus.SUCCEEDED, outcome(true, true)),
            st(OpStatus.SUCCEEDED, outcome(false, false)),
            st(OpStatus.SUCCEEDED, outcome(false, true)),
            st(OpStatus.FAILED, e = EngineError("Device", "unplugged", "Reconnect", 50, true), done = 50),
            st(OpStatus.INTERRUPTED, done = 40),
            st(OpStatus.CANCELLED, e = EngineError("Cancelled", "cancelled", null, 0, false)),
        )
        for (c in cases) {
            val x = explain(c)!!
            assertTrue(x.whatFailed.isNotBlank() && x.whatIsKnown.isNotBlank() && x.driveState.isNotBlank() && x.nextStep.isNotBlank())
        }
        assertTrue(explain(cases[3])!!.driveState.contains("partially overwritten"))
        assertTrue(explain(cases[4])!!.driveState.contains("partially overwritten"))
        assertEquals("The drive was not modified.", explain(cases[5])!!.driveState)
        assertTrue(explain(cases[2])!!.driveState.contains("Do not use"))
    }

    // ---- measured rate and ETA -------------------------------------------------------------------

    @Test fun noRateOrEtaWithoutEnoughData() {
        val early = transferStats(nowMs = 2_000, startedAtMs = 0, phaseStartedAtMs = 0, phaseStartBytes = 0, doneBytes = 50L shl 20, totalBytes = 1L shl 30)
        assertEquals(2_000, early.elapsedMs); assertNull(early.bytesPerSecond); assertNull(early.etaSeconds)
        val noProgress = transferStats(10_000, 0, 0, 0, 0, 1L shl 30)
        assertNull(noProgress.bytesPerSecond); assertNull(noProgress.etaSeconds)
    }

    @Test fun rateWithoutEtaBetweenThresholds() {
        val s = transferStats(4_000, 0, 0, 0, 40L shl 20, 1L shl 30)
        assertEquals(10.0 * (1 shl 20), s.bytesPerSecond!!, 1.0)
        assertNull(s.etaSeconds)
    }

    @Test fun etaIsMeasuredNotAssumed() {
        // 100 MiB in 10 s = 10 MiB/s; 900 MiB left -> 90 s
        val s = transferStats(10_000, 0, 0, 0, 100L shl 20, 1000L shl 20)
        assertEquals(90L, s.etaSeconds)
        // no ETA once complete
        assertNull(transferStats(10_000, 0, 0, 0, 1000L shl 20, 1000L shl 20).etaSeconds)
    }

    @Test fun rateIsMeasuredPerPhase() {
        // verify phase began at t=100s with 1000 MiB done; 50 MiB re-read in 10 s => 5 MiB/s, not the lifetime average
        val s = transferStats(110_000, 0, 100_000, 1000L shl 20, 1050L shl 20, 2000L shl 20)
        assertEquals(5.0 * (1 shl 20), s.bytesPerSecond!!, 1.0)
        assertEquals(110_000, s.elapsedMs)
    }

    @Test fun formatting() {
        assertEquals("1:05", formatDuration(65)); assertEquals("1:01:01", formatDuration(3661)); assertEquals("0:00", formatDuration(-5))
        assertEquals("measuring…", formatRate(null)); assertEquals("1.0 MiB/s", formatRate((1 shl 20).toDouble()))
        assertEquals("50.0%", percentText(50, 100)); assertEquals("0.0%", percentText(5, 0)); assertEquals("100.0%", percentText(500, 100))
    }

    @Test fun repositoryTracksPhaseStartSoRateRestartsWhenVerificationBegins() {
        OperationRepository.uninstallForTest()
        var now = 0L
        OperationRepository.clock = { now }
        OperationRepository.cancelSink = object : CancelSink { override fun clear() {}; override fun cancel() {} }
        OperationRepository.install(object : OperationStore {
            var d: String? = null
            override fun load() = d
            override fun save(json: String): Boolean { d = json; return true }
            override fun clear(): Boolean { d = null; return true }
        })
        now = 1_000
        OperationRepository.begin("a", 100, "d", "f")
        now = 5_000; OperationRepository.progress(1, 100, 100)
        now = 6_000; OperationRepository.progress(3, 10, 100)
        val s = OperationRepository.state.value
        assertEquals(3, s.phase); assertEquals(6_000, s.phaseStartedAtMs); assertEquals(10, s.phaseStartBytes)
        OperationRepository.uninstallForTest()
    }

    @Test fun lateProgressCannotResurrectAFinishedOperation() {
        OperationRepository.uninstallForTest()
        OperationRepository.cancelSink = object : CancelSink { override fun clear() {}; override fun cancel() {} }
        OperationRepository.install(object : OperationStore {
            var d: String? = null
            override fun load() = d
            override fun save(json: String): Boolean { d = json; return true }
            override fun clear(): Boolean { d = null; return true }
        })
        OperationRepository.begin("a", 100, "d", "f")
        OperationRepository.finish(EngineResult.Err(EngineError("Device", "gone", null, 10, true)))
        OperationRepository.progress(1, 99, 100)
        assertEquals(OpStatus.FAILED, OperationRepository.state.value.status)
        assertEquals(0, OperationRepository.state.value.doneBytes)
        OperationRepository.uninstallForTest()
    }

    // ---- diagnostic report -----------------------------------------------------------------------

    private fun probe(serial: String?) = DeviceProbe(
        path = "usb:1-2", vendor = "ACME", model = "Stick", serial = serial, vendorId = 0x1234, productId = 0xabcd,
        capacityBytes = 8L shl 20, blockSize = 512, connection = "usb", fingerprint = "fp", confirmationPhrase = "ERASE usb:1-2",
        eligible = true, ineligibleReason = null, syncCacheSupported = true, log = listOf("opened ACME Stick serial SN-12345-XYZ"),
        writeProtected = false,
    )

    private fun input(log: List<String> = emptyList(), state: OperationState = st(OpStatus.FAILED, e = EngineError("Device", "unplugged", "Reconnect", 5, true), done = 5)) =
        ReportInput("0.2.0", "2", 34, "bootforge 0.2.0", state, probe("SN-12345-XYZ"), null, log)

    @Test fun reportNeverContainsSerialOrImageName() {
        val r = buildDiagnosticReport(input(listOf("reading secret-image.iso on SN-12345-XYZ")))
        assertFalse(r, r.contains("SN-12345-XYZ"))
        assertFalse(r, r.contains("secret-image.iso"))
        assertTrue(r.contains("[serial]") && r.contains("[image]"))
        assertTrue(r.contains("1234:abcd"))
    }

    @Test fun reportStatesWhatFailedAndDriveState() {
        val r = buildDiagnosticReport(input())
        assertTrue(r.contains("What failed: Device: unplugged"))
        assertTrue(r.contains("partially overwritten"))
        assertTrue(r.contains("write-protected: false"))
    }

    @Test fun reportIsBoundedAndKeepsTheNewestLines() {
        val log = (1..5000).map { "line $it " + "x".repeat(500) }
        val r = buildDiagnosticReport(input(log))
        assertTrue(r.length <= REPORT_MAX_CHARS + 40)
        assertTrue(r.contains("line 5000 "))
        assertFalse(r.contains("line 1 "))
        assertTrue(r.lines().all { it.length <= REPORT_MAX_LINE_CHARS + 1 })
    }

    @Test fun reportStripsControlCharacters() {
        val r = buildDiagnosticReport(input(listOf("bad\u0000\u001b[31mline\r\nnext")))
        assertFalse(r.contains('\u0000')); assertFalse(r.contains('\u001b')); assertFalse(r.contains('\r'))
    }

    // ---- analysis / probe parsing ----------------------------------------------------------------------

    @Test fun compatibilityIsParsedAndDefaultsToUnknownWhenAbsent() {
        val base = """{"ok":true,"report":{"size_bytes":1,"container":"RawDisk","hybrid":"Mbr","os":"Linux","arch":[],"raw_write_viable":true,"warnings":[]},
            "recommendation":{"profile":"GenericHybrid","method":"RawWrite","executable":true,"reasons":[]}"""
        val withC = (parseImageAnalysis(base + ""","compatibility":{"level":"SUPPORTED","explanation":"ok"}}""") as EngineResult.Ok).value
        assertEquals("SUPPORTED", withC.compatibility); assertEquals("ok", withC.compatibilityExplanation)
        val without = (parseImageAnalysis("$base}") as EngineResult.Ok).value
        assertEquals("UNKNOWN", without.compatibility)
    }

    @Test fun writeProtectIsTriStateInTheProbe() {
        fun p(extra: String) = """{"ok":true,"identity":{"path":"p","vendor":"v","model":"m","capacity_bytes":1,"logical_block_size":512,"connection":"usb"},
            "fingerprint":"f","confirmation_phrase":"x","eligible":true$extra,"log":[]}"""
        assertEquals(true, (parseDeviceProbe(p(""","write_protected":true""")) as EngineResult.Ok).value.writeProtected)
        assertEquals(false, (parseDeviceProbe(p(""","write_protected":false""")) as EngineResult.Ok).value.writeProtected)
        assertNull((parseDeviceProbe(p(""","write_protected":null""")) as EngineResult.Ok).value.writeProtected)
        assertNull((parseDeviceProbe(p("")) as EngineResult.Ok).value.writeProtected)
        assertNotNull(parseDeviceProbe(p("")))
    }

    // ---- classification (0.4.0) -----------------------------------------------------------------------

    private val analysisBase = """{"ok":true,"report":{"size_bytes":1,"container":"Iso9660","hybrid":"MbrAndGpt","os":"Linux","arch":["X64"],"raw_write_viable":true,"warnings":[]},
        "recommendation":{"profile":"LinuxHybridIso","method":"RawWrite","executable":true,"reasons":[]},
        "compatibility":{"level":"SUPPORTED","explanation":"ok"}"""

    @Test fun classificationAndProfileDetailAreParsed() {
        val json = analysisBase + ""","classification":{"class":"VERIFIED_HYBRID","confidence":"HIGH","family":"Linux Mint",
            "evidence":["volume label: Linux Mint 22.3","found casper"],"limitations":["does not prove the drive will boot"]},
            "profile_detail":{"name":"Linux Hybrid ISO","characteristics":"c","partition_scheme":"p","filesystem":"f","bios_boot":"b","uefi_boot":"u",
            "secure_boot":"s","external_tools":"None","verification":"v","known_limitations":"l"}}"""
        val a = (parseImageAnalysis(json) as EngineResult.Ok).value
        val c = a.classification!!
        assertEquals("VERIFIED_HYBRID", c.mediaClass); assertEquals("HIGH", c.confidence); assertEquals("Linux Mint", c.family)
        assertEquals(2, c.evidence.size); assertEquals(1, c.limitations.size)
        assertEquals("Linux Hybrid ISO", a.profileDetail!!.name); assertEquals("None", a.profileDetail!!.externalTools)
    }

    @Test fun anOlderNativeLibraryWithoutClassificationStillParses() {
        val a = (parseImageAnalysis("$analysisBase}") as EngineResult.Ok).value
        assertNull(a.classification); assertNull(a.profileDetail)
        assertEquals("SUPPORTED", a.compatibility)
    }

    @Test fun nullFamilyAndProfileDetailAreHandled() {
        val json = analysisBase + ""","classification":{"class":"UNKNOWN","confidence":"LOW","family":null,"evidence":[],"limitations":[]},"profile_detail":null}"""
        val a = (parseImageAnalysis(json) as EngineResult.Ok).value
        assertNull(a.classification!!.family); assertNull(a.profileDetail)
    }

    @Test fun classLabelsAreHonestAndUnknownValuesAreNotUpgraded() {
        assertEquals("Not recognised", mediaClassLabel("UNKNOWN"))
        assertEquals("Windows installation media", mediaClassLabel("WINDOWS_INSTALLER"))
        assertEquals("SOMETHING_NEW", mediaClassLabel("SOMETHING_NEW"))
        assertEquals("Low confidence", confidenceLabel("LOW"))
        val c = MediaClassification("VERIFIED_HYBRID", "HIGH", "Linux Mint", emptyList(), emptyList())
        val s = classificationSummary(c)
        assertTrue(s.contains("Linux Mint") && s.contains("name hint") && s.contains("does not prove the drive will boot"))
    }

    @Test fun shareableEvidenceDropsTheVolumeLabel() {
        val c = MediaClassification("UNKNOWN", "LOW", null, listOf("volume label: MY PRIVATE NAME", "found casper"), emptyList())
        assertEquals(listOf("found casper"), shareableEvidence(c))
    }

    // ---- write verdict is separate from the image type -----------------------------------------------

    private val rescueJson = """{"ok":true,"report":{"size_bytes":1,"container":"Iso9660","hybrid":"None","os":"Unknown","arch":["X64"],"raw_write_viable":false,"warnings":[]},
        "recommendation":{"profile":null,"method":null,"executable":false,"reasons":["ISO is not hybrid"]},
        "compatibility":{"level":"UNSUPPORTED","explanation":"no writing strategy"},
        "classification":{"class":"RESCUE_MEDIA","confidence":"MEDIUM","family":"Sergei Strelec","evidence":["found sstr"],"limitations":[],
            "environments":["WINDOWS_PE_BOOT_SET","GRUB_MENU"]},
        "strategy":{"selected":null,"selected_name":null,"fallback":"none","candidates":[
            {"id":"RAW_IMAGE_WRITE","name":"Raw image write","status":"IMPLEMENTED","applies":false,"usable":false,"why":["no hybrid table"],"blocked_by":null},
            {"id":"WINDOWS_PE_NTFS_CHAIN","name":"Windows PE rescue media (NTFS + UEFI:NTFS chain)","status":"NOT_IMPLEMENTED","applies":true,"usable":false,
             "why":["own boot manager"],"blocked_by":"needs an NTFS writer"},
            {"id":"GRUB_UEFI_CHAIN","name":"GRUB / UEFI boot chain","status":"NOT_IMPLEMENTED","applies":false,"usable":false,"why":["x"],"blocked_by":"y"}]}}"""

    @Test fun strategyAndEnvironmentsAreParsed() {
        val a = (parseImageAnalysis(rescueJson) as EngineResult.Ok).value
        assertNull(a.strategy!!.selected); assertEquals("none", a.strategy!!.fallback)
        assertEquals(3, a.strategy!!.candidates.size)
        assertEquals(listOf("WINDOWS_PE_BOOT_SET", "GRUB_MENU"), a.classification!!.environments)
    }

    @Test fun aRecognisedImageTypeNeverImpliesItCanBeWritten() {
        val a = (parseImageAnalysis(rescueJson) as EngineResult.Ok).value
        assertEquals("RESCUE_MEDIA", a.classification!!.mediaClass)
        val v = writeVerdict(a)
        assertTrue(v, v.contains("cannot write") && v.contains("Nothing will be written"))
        assertFalse(v.contains("can write this image"))
    }

    @Test fun missingStrategiesAreListedOnlyWhenTheyMatchTheImageAndNameTheirBlocker() {
        val a = (parseImageAnalysis(rescueJson) as EngineResult.Ok).value
        val lines = missingStrategyLines(a)
        assertEquals(1, lines.size)
        assertTrue(lines[0].contains("NTFS") && lines[0].contains("not in this version") && lines[0].contains("needs an NTFS writer"))
    }

    @Test fun firmwareIsNotApplicableWhenNothingWillBeWritten() {
        val a = (parseImageAnalysis(rescueJson) as EngineResult.Ok).value
        val f = firmwareLines(a)
        assertEquals(1, f.size)
        assertTrue(f[0].second.contains("nothing will be written"))
        assertTrue(VERIFICATION_NOTE.contains("nothing has been written, read back or booted"))
    }

    @Test fun aSelectedStrategyIsNamedInTheVerdictAndOlderLibrariesStillWork() {
        val a = (parseImageAnalysis(analysisBase + ""","strategy":{"selected":"RAW_IMAGE_WRITE","selected_name":"Raw image write","fallback":"none","candidates":[]}}""") as EngineResult.Ok).value
        assertEquals("BootForge can write this image using: Raw image write.", writeVerdict(a))
        val old = (parseImageAnalysis("$analysisBase}") as EngineResult.Ok).value
        assertNull(old.strategy)
        assertTrue(writeVerdict(old).contains("raw write"))
        assertTrue(missingStrategyLines(old).isEmpty())
        assertEquals("GRUB boot menu", environmentLabel("GRUB_MENU"))
        assertEquals("NEW_ONE", environmentLabel("NEW_ONE"))
    }

    @Test fun readinessHintNamesTheFirstMissingStep() {
        assertEquals("Choose an image first.", readinessHint(true, false, null, false, false, null))
        assertEquals("Choose a USB drive.", readinessHint(true, true, true, false, false, null))
        assertEquals(
            "Select the drive again so BootForge can check it before writing.",
            readinessHint(true, true, true, true, false, null),
        )
    }

    @Test fun readinessHintIsNullOnlyWhenEverythingIsReady() {
        assertNull(readinessHint(true, true, true, true, true, true))
        assertTrue(readinessHint(false, true, true, true, true, true)!!.contains("engine"))
        assertTrue(readinessHint(true, true, false, true, true, true)!!.contains("cannot write"))
        assertTrue(readinessHint(true, true, true, true, true, false)!!.contains("cannot be used"))
    }
}
