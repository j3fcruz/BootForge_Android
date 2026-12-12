package com.patronhubdevs.bootforge

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class ToolsTest {
    private val inspectionJson = """{"ok":true,"kind":"PARTITION_INSPECTION","read_only":true,
      "identity":{"path":"usb:1","vendor":"Acme","model":"Stick","serial":"S","vendor_id":4660,"product_id":43981,"capacity_bytes":16000000000,"logical_block_size":512,"connection":"usb","removable":true},
      "media":{"block_size":512,"capacity_bytes":16000000000,"table":"GPT","gpt_valid":true,"gpt_backup_present":true,"disk_signature":null,"whole_drive_filesystem":null,
       "partitions":[{"index":1,"start_lba":2048,"sectors":30000000,"size_bytes":15360000000,"type":"EFI System","name":"BOOTFORGE","bootable_flag":false,"is_esp":true,"filesystem":"FAT32","label":"WIN11"}],
       "boot_files":[{"path":"EFI/BOOT/BOOTX64.EFI","size":1234,"partition":1,"role":"UEFI fallback loader (x64)"}],
       "uefi_architectures":["x64"],"notes":["File systems are recognised by signature only; their health is not checked."]},"log":[]}"""

    @Test fun partitionInspectionParsesIdentityTableAndFiles() {
        val m = (parseMediaInspection(inspectionJson) as EngineResult.Ok).value
        assertEquals("GPT", m.table); assertEquals(true, m.gptValid)
        assertEquals(1, m.partitions.size)
        val p = m.partitions[0]
        assertTrue(p.isEsp); assertEquals("FAT32", p.filesystem); assertEquals("WIN11", p.label); assertEquals(15360000000L, p.sizeBytes)
        assertEquals("EFI/BOOT/BOOTX64.EFI", m.bootFiles[0].path)
        assertEquals(listOf("x64"), m.uefiArchitectures)
        assertEquals("1234:abcd", usbIdText(m.vendorId, m.productId))
        assertNull(m.diskSignature)
    }

    @Test fun usbIdsAreFormattedOrReportedMissing() {
        assertEquals("1234:abcd", usbIdText(0x1234, 0xABCD))
        assertEquals("0781:5567", usbIdText(0x781, 0x5567))
        assertEquals("not reported", usbIdText(null, 5))
        assertEquals("not reported", usbIdText(5, null))
    }

    @Test fun anErrorResultIsAnErrorWithTheEngineMessage() {
        val j = """{"ok":false,"error":{"class":"Disconnected","message":"device disconnected","recovery":"Reconnect","bytes_written":0,"target_modified":false}}"""
        val e = (parseMediaInspection(j) as EngineResult.Err).error
        assertEquals("Disconnected", e.cls)
        assertTrue(toolErrorAdvice(e).contains("Nothing was changed"))
        assertTrue(toolErrorAdvice(e).contains("disconnected"))
        assertEquals("Cancelled. Nothing was changed.", toolErrorAdvice(EngineError("Cancelled", "x", null, 0, false)))
        assertEquals("Try X", toolErrorAdvice(EngineError("Device:Io", "x", "Try X", 0, false)))
    }

    @Test fun readSpeedParsesAndIsWordedInMBPerSecond() {
        val r = (parseReadSpeed("""{"ok":true,"bytes_read":268435456,"seconds":10.0,"mib_per_s":25.6,"slowest_mib_per_s":20.0}""") as EngineResult.Ok).value
        assertEquals(268435456L, r.bytesRead)
        assertEquals("26.8 MB/s", mbPerSecond(25.6))
        assertTrue(readSpeedText(r).contains("26.8 MB/s")); assertTrue(readSpeedText(r).contains("256.0 MiB"))
        assertTrue(readSpeedText(r).contains("first"))
    }

    private fun check(json: String) = (parseBootMediaCheck(json) as EngineResult.Ok).value
    private val mediaPart = """"media":{"block_size":512,"capacity_bytes":100,"table":"GPT","gpt_valid":true,"gpt_backup_present":true,"disk_signature":null,"whole_drive_filesystem":null,
        "partitions":[{"index":1,"start_lba":2048,"sectors":10,"size_bytes":5120,"type":"EFI System","name":null,"bootable_flag":false,"is_esp":true,"filesystem":"FAT32","label":null}],
        "boot_files":[],"uefi_architectures":UEFI,"notes":[]}"""

    private fun extractJson(verified: Boolean, uefi: String) = """{"ok":true,"data_verified":$verified,
        "detail":{"method":"IsoExtract","files":12,"directories":3,"bytes_compared":99,"checks":["boot sector valid"],"reason":${if (verified) "null" else "\"verification mismatch: file differs\""}},
        ${mediaPart.replace("UEFI", uefi)},"boot_verified":false,"boot_tested":false}"""

    @Test fun matchingDataIsNeverWordedAsABootResult() {
        val c = check(extractJson(true, """["x64"]"""))
        assertTrue(c.dataVerified)
        assertEquals("Data matches the image", bootMediaHeadline(c))
        val all = (listOf(bootMediaHeadline(c), bootMediaDataLine(c), BOOT_NOT_VERIFIED_NOTE) + bootMediaFindings(c).map { it.text }).joinToString(" ").lowercase()
        assertFalse("must not say it boots", all.contains("will boot") || all.contains("boots successfully") || all.contains("is bootable"))
        assertTrue(BOOT_NOT_VERIFIED_NOTE.contains("Only starting a computer"))
        assertTrue(bootMediaDataLine(c).contains("12 files"))
    }

    @Test fun aDamagedExtractionIsReportedWithItsReason() {
        val c = check(extractJson(false, "[]"))
        assertFalse(c.dataVerified)
        assertEquals("Data does NOT match the image", bootMediaHeadline(c))
        assertTrue(bootMediaDataLine(c).contains("file differs"))
    }

    @Test fun extractedMediaWithoutAFallbackLoaderGetsAWarning() {
        val f = bootMediaFindings(check(extractJson(true, "[]")))
        assertTrue(f.any { it.level == FindingLevel.WARNING && it.text.contains("fallback loader") })
        assertTrue(bootMediaFindings(check(extractJson(true, """["x64"]"""))).any { it.level == FindingLevel.OK && it.text.contains("x64") })
    }

    @Test fun aRawCheckReportsTheByteOfFirstDifference() {
        val j = """{"ok":true,"data_verified":false,"detail":{"method":"RawWrite","bytes_compared":1000,"first_mismatch":4096},
            "media":{"block_size":512,"capacity_bytes":100,"table":"MBR","gpt_valid":null,"gpt_backup_present":null,"disk_signature":"0000ABCD","whole_drive_filesystem":null,"partitions":[],"boot_files":[],"uefi_architectures":[],"notes":[]},
            "boot_verified":false}"""
        val c = check(j)
        assertEquals(4096L, c.firstMismatch)
        assertTrue(bootMediaDataLine(c).contains("byte 4096"))
        val ok = check(j.replace("false,\"detail\"", "true,\"detail\"").replace("\"first_mismatch\":4096", "\"first_mismatch\":null"))
        assertTrue(bootMediaDataLine(ok).contains("identical"))
    }

    @Test fun theNativeBootVerifiedFlagIsIgnoredSoTheAppCannotClaimABoot() {
        // Even if a future native build sent boot_verified=true, nothing here reads it.
        val c = check(extractJson(true, """["x64"]""").replace("\"boot_verified\":false", "\"boot_verified\":true"))
        val text = (bootMediaFindings(c).map { it.text } + bootMediaDataLine(c) + bootMediaHeadline(c)).joinToString(" ").lowercase()
        assertFalse(text.contains("boot verified") || text.contains("boots"))
    }

    @Test fun androidLimitationsAreStatedUpFront() {
        val t = ANDROID_LIMITATION_LINES.joinToString(" ")
        assertTrue(t.contains("without root")); assertTrue(t.contains("FAT12/16/32")); assertTrue(t.contains("Encrypted")); assertTrue(t.contains("UAS"))
    }

    @Test fun tableNamesAreHumanReadable() {
        assertEquals("none", tableDescription("NONE")); assertEquals("GPT (damaged)", tableDescription("GPT_INVALID"))
    }

    @Test fun isoInspectorGetsWimFilesFromTheClassification() {
        val j = """{"ok":true,"report":{"size_bytes":5000000000,"container":"Iso9660","hybrid":"None","os":"Windows","arch":["X64"],"volume_id":"WIN","bios_boot":true,"efi_boot":true,
          "raw_write_viable":false,"warnings":[]},"compatibility":{"level":"SUPPORTED_WITH_LIMITATIONS","explanation":"x"},
          "recommendation":{"profile":"WindowsUefi","method":"IsoExtract","executable":true,"reasons":[]},
          "classification":{"class":"WINDOWS_INSTALLER","confidence":"HIGH","family":null,"environments":["WINDOWS_SETUP"],"evidence":["sources/boot.wim"],"limitations":[],
            "wim":[{"path":"sources/boot.wim","size":400000000,"valid":true,"images":2,"compression":"LZX"},{"path":"sources/install.wim","size":4000000000,"valid":true,"images":null,"compression":null}]}}"""
        val a = (parseImageAnalysis(j) as EngineResult.Ok).value
        assertEquals(2, a.wimFiles.size)
        assertEquals("sources/boot.wim", a.wimFiles[0].path); assertEquals(2L, a.wimFiles[0].images); assertEquals("LZX", a.wimFiles[0].compression)
        assertNull(a.wimFiles[1].images)
        assertEquals(listOf("X64"), a.arch); assertEquals(true, a.efiBoot)
    }
}
