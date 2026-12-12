package com.patronhubdevs.bootforge

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.util.TimeZone

class DashboardModelTest {
    private val empty = DashboardInput(
        engineError = null, usbDeviceCount = 0, usbSupportedCount = 0, driveSelected = false, driveLabel = null, drive = null,
        imageName = null, image = null, op = OperationState(), mediaCheck = null,
    )
    private val drive = DriveFacts("Acme Stick", 16_000_000_000, "usb", "1234:abcd", true, null)
    private val image = ImageFacts(3_000_000_000, "SUPPORTED", "LINUX_LIVE", "Linux Mint", "HIGH", "RAW", true)

    private fun media() = MediaInspection(512, 1, "GPT", true, true, null, emptyList(), null, emptyList(), emptyList(), emptyList())

    @Test fun an_empty_application_shows_no_invented_data() {
        val m = buildDashboard(empty)
        assertEquals("No USB device connected", m.usb.status?.text)
        assertTrue(m.usb.rows.isEmpty())
        assertNull(m.device.status); assertTrue(m.device.rows.isEmpty()); assertEquals("No drive selected.", m.device.note)
        assertNull(m.iso.status); assertTrue(m.iso.rows.isEmpty()); assertEquals("No image selected.", m.iso.note)
        assertTrue(m.lastOperation.rows.isEmpty()); assertNull(m.lastOperation.status)
        assertTrue(m.lastOperation.note!!.contains("No operation"))
        assertTrue(m.verification.rows.isEmpty()); assertEquals("No verification result yet.", m.verification.note)
        assertFalse(m.canWrite); assertFalse(m.canViewReport)
        assertEquals("Choose an image first.", m.readiness)
    }

    @Test fun drive_card_reports_only_what_the_probe_returned() {
        val m = buildDashboard(empty.copy(usbDeviceCount = 1, usbSupportedCount = 1, driveSelected = true, drive = drive))
        assertEquals("USB drive connected", m.usb.status?.text); assertEquals(FindingLevel.OK, m.usb.status?.level)
        assertEquals("ELIGIBLE", m.device.status?.text)
        val rows = m.device.rows.associate { it.label to it.value }
        assertEquals("Acme Stick", rows["Device"]); assertEquals("USB", rows["Connection"]); assertEquals("1234:abcd", rows["USB ID"])
        assertTrue(rows["Reported capacity"]!!.contains("GiB") || rows["Reported capacity"]!!.contains("GB"))
    }

    @Test fun selected_but_unprobed_drive_is_not_checked_and_has_no_capacity() {
        val m = buildDashboard(empty.copy(usbDeviceCount = 1, usbSupportedCount = 1, driveSelected = true, driveLabel = "Acme"))
        assertEquals("NOT CHECKED", m.device.status?.text)
        assertTrue(m.device.rows.none { it.label.contains("capacity") })
    }

    @Test fun ineligible_drive_shows_the_reason_and_blocks_writing() {
        val bad = drive.copy(eligible = false, ineligibleReason = "no serial number")
        val m = buildDashboard(empty.copy(usbDeviceCount = 1, usbSupportedCount = 1, driveSelected = true, drive = bad, imageName = "a.iso", image = image))
        assertEquals("NOT ELIGIBLE", m.device.status?.text); assertEquals(FindingLevel.ERROR, m.device.status?.level)
        assertEquals("no serial number", m.device.note)
        assertFalse(m.canWrite)
    }

    @Test fun unsupported_usb_device_is_reported_as_such() {
        val m = buildDashboard(empty.copy(usbDeviceCount = 2, usbSupportedCount = 0))
        assertEquals(FindingLevel.WARNING, m.usb.status?.level)
        assertTrue(m.usb.note!!.contains("Mass Storage"))
    }

    @Test fun iso_card_shows_type_confidence_and_compatibility_without_claiming_boot() {
        val m = buildDashboard(empty.copy(imageName = "mint.iso", image = image))
        assertEquals("SUPPORTED", m.iso.status?.text); assertEquals(FindingLevel.OK, m.iso.status?.level)
        val rows = m.iso.rows.associate { it.label to it.value }
        assertEquals("mint.iso", rows["File"]); assertEquals("High confidence", rows["Confidence"])
        assertTrue(rows["Detected type"]!!.contains("Linux Mint"))
        assertTrue(m.iso.note!!.contains("does not prove"))
    }

    @Test fun unwritable_and_invalid_images_are_flagged() {
        val m = buildDashboard(empty.copy(imageName = "x.iso", image = image.copy(compatibility = "UNSUPPORTED", writable = false)))
        assertEquals(FindingLevel.ERROR, m.iso.status?.level)
        assertEquals("no", m.iso.rows.first { it.label == "BootForge can write it" }.value)
        assertEquals(FindingLevel.ERROR, compatibilityLevel("INVALID_IMAGE"))
        assertEquals(FindingLevel.WARNING, compatibilityLevel("UNKNOWN"))
    }

    @Test fun image_not_yet_analysed_shows_only_its_name() {
        val m = buildDashboard(empty.copy(imageName = "x.iso"))
        assertEquals(1, m.iso.rows.size); assertNull(m.iso.status)
    }

    @Test fun can_write_needs_engine_image_and_eligible_drive() {
        val base = empty.copy(usbDeviceCount = 1, usbSupportedCount = 1, driveSelected = true, drive = drive, imageName = "a.iso", image = image)
        assertTrue(buildDashboard(base).canWrite); assertNull(buildDashboard(base).readiness)
        assertFalse(buildDashboard(base.copy(engineError = "no library")).canWrite)
        assertTrue(buildDashboard(base.copy(engineError = "no library")).readiness!!.contains("no library"))
        assertFalse(buildDashboard(base.copy(image = image.copy(writable = false))).canWrite)
    }

    private fun finishedWrite(verified: Boolean?, status: OpStatus = OpStatus.SUCCEEDED) = OperationState(
        status = status, imageName = "mint.iso", devicePath = "usb:1", startedAtMs = 1_700_000_000_000, message = "Done",
        outcome = if (verified == null) null else WriteOutcome(
            imageBytes = 1, sha256 = null, verified = verified == true, verificationPerformed = true, seconds = 1.0, mibPerSecond = 1.0,
            bufferBytes = 1, syncCacheSupported = true, bootTested = false, log = emptyList(),
        ),
    )

    @Test fun last_operation_lists_recorded_facts_and_the_time_in_the_given_zone() {
        val m = buildDashboard(empty.copy(op = finishedWrite(true)))
        assertEquals("SUCCEEDED", m.lastOperation.status?.text); assertEquals(FindingLevel.OK, m.lastOperation.status?.level)
        val rows = m.lastOperation.rows.associate { it.label to it.value }
        assertEquals("Image write", rows["Type"]); assertEquals("mint.iso", rows["Image"]); assertEquals("usb:1", rows["Drive"])
        assertEquals("2023-11-14 22:13", formatTimestamp(1_700_000_000_000, TimeZone.getTimeZone("UTC")))
        assertTrue(m.canViewReport)
        assertTrue(m.lastOperation.note!!.contains("most recent"))
    }

    @Test fun failed_and_cancelled_operations_are_not_shown_as_success() {
        for (s in listOf(OpStatus.FAILED, OpStatus.CANCELLED, OpStatus.INTERRUPTED)) {
            val m = buildDashboard(empty.copy(op = finishedWrite(null, s)))
            assertEquals(FindingLevel.ERROR, m.lastOperation.status?.level)
            assertTrue(m.verification.rows.single().value.startsWith("No result"))
        }
    }

    @Test fun running_operation_is_not_yet_a_report_and_has_no_verification() {
        val m = buildDashboard(empty.copy(op = OperationState(status = OpStatus.RUNNING, startedAtMs = 5)))
        assertFalse(m.canViewReport); assertTrue(m.verification.rows.isEmpty())
    }

    @Test fun verification_card_separates_verified_failed_and_not_performed() {
        assertEquals(FindingLevel.OK, buildDashboard(empty.copy(op = finishedWrite(true))).verification.rows.single().level)
        assertEquals(FindingLevel.ERROR, buildDashboard(empty.copy(op = finishedWrite(false))).verification.rows.single().level)
        val noVerify = finishedWrite(true).let { it.copy(outcome = it.outcome!!.copy(verificationPerformed = false)) }
        val row = buildDashboard(empty.copy(op = noVerify)).verification.rows.single()
        assertEquals("NOT PERFORMED", row.value); assertEquals(FindingLevel.WARNING, row.level)
        assertNotNull(buildDashboard(empty.copy(op = noVerify)).verification.note)
    }

    @Test fun media_check_result_appears_and_never_says_boot_verified() {
        val check = BootMediaCheck(true, "RawWrite", null, 10, 0, emptyList(), null, media())
        val m = buildDashboard(empty.copy(mediaCheck = check))
        assertEquals("Data matches the image", m.verification.rows.single().value)
        val all = (m.verification.rows.map { it.value } + m.verification.note.orEmpty()).joinToString(" ").lowercase()
        assertFalse(all.contains("boot verified")); assertTrue(all.contains("not boot verification"))
        val bad = buildDashboard(empty.copy(mediaCheck = check.copy(dataVerified = false)))
        assertEquals(FindingLevel.ERROR, bad.verification.rows.single().level)
    }

    @Test fun capacity_test_records_are_described_as_such_and_have_no_write_verification() {
        val m = buildDashboard(empty.copy(op = OperationState(status = OpStatus.SUCCEEDED, kind = OpKind.CAPACITY_TEST, startedAtMs = 7, message = "ok")))
        assertEquals("Capacity test", m.lastOperation.rows.first { it.label == "Type" }.value)
        assertTrue(m.verification.rows.isEmpty())
    }
}
