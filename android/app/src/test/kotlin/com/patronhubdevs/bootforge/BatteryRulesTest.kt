package com.patronhubdevs.bootforge

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class BatteryRulesTest {
    // Mock data: tests only. Production reads the real battery in AndroidBattery.kt.
    private fun snap(pct: Int?, charging: Boolean? = false, plugged: Boolean? = charging) = BatterySnapshot(pct, charging, plugged)
    private val GIB = 1L shl 30

    @Test fun at_100_percent_writing_is_allowed_without_warning() {
        val v = evaluateBattery(snap(100), GIB)
        assertEquals(BatteryLevel.OK, v.level); assertTrue(v.canStart); assertFalse(v.needsConfirmation)
        assertEquals("100%", v.batteryText); assertEquals("OK", v.statusText)
    }

    @Test fun at_50_percent_writing_is_allowed_without_warning() {
        val v = evaluateBattery(snap(50), GIB)
        assertEquals(BatteryLevel.OK, v.level); assertTrue(v.canStart); assertFalse(v.needsConfirmation)
    }

    @Test fun at_25_percent_is_the_lowest_unwarned_level() {
        val v = evaluateBattery(snap(25), GIB)
        assertEquals(BatteryLevel.OK, v.level); assertFalse(v.needsConfirmation)
    }

    @Test fun at_24_percent_a_warning_needs_confirmation_but_does_not_block() {
        val v = evaluateBattery(snap(24), GIB)
        assertEquals(BatteryLevel.LOW, v.level); assertTrue(v.canStart); assertTrue(v.needsConfirmation)
        assertTrue(v.message.contains("shuts down unexpectedly")); assertTrue(v.message.contains("Connect a charger"))
    }

    @Test fun at_10_percent_it_is_still_a_warning_not_a_block() {
        val v = evaluateBattery(snap(10), GIB)
        assertEquals(BatteryLevel.LOW, v.level); assertTrue(v.canStart); assertTrue(v.needsConfirmation)
    }

    @Test fun below_10_percent_a_new_write_is_blocked() {
        for (p in listOf(9, 5, 1, 0)) {
            val v = evaluateBattery(snap(p), GIB)
            assertEquals(BatteryLevel.CRITICAL, v.level); assertFalse(p.toString(), v.canStart); assertFalse(v.needsConfirmation)
            assertTrue(v.message.contains("Charge the phone"))
        }
    }

    @Test fun boundaries_are_exactly_9_10_24_25() {
        assertEquals(BatteryLevel.CRITICAL, levelFor(9)); assertEquals(BatteryLevel.LOW, levelFor(10))
        assertEquals(BatteryLevel.LOW, levelFor(24)); assertEquals(BatteryLevel.OK, levelFor(25))
    }

    @Test fun charging_state_is_reported_but_never_changes_the_thresholds() {
        assertEquals("Charging (USB)", evaluateBattery(BatterySnapshot(60, true, true, "USB")).powerText)
        assertEquals("Not charging (running on battery)", evaluateBattery(snap(60, false)).powerText)
        assertEquals("External power connected, not charging", evaluateBattery(BatterySnapshot(60, false, true)).powerText)
        // A charger does not rescue a critical battery, and the message does not promise it will power the drive.
        val crit = evaluateBattery(snap(5, charging = true))
        assertFalse(crit.canStart); assertTrue(crit.message.contains("does not guarantee"))
        val low = evaluateBattery(snap(15, charging = true))
        assertTrue(low.needsConfirmation); assertTrue(low.message.contains("does not guarantee"))
    }

    @Test fun charger_is_recommended_only_for_long_operations_when_not_charging() {
        assertNotNull(evaluateBattery(snap(80, false), 8 * GIB).recommendation)
        assertNull(evaluateBattery(snap(80, true), 8 * GIB).recommendation)
        assertNull(evaluateBattery(snap(80, false), GIB / 2).recommendation)
        assertTrue(evaluateBattery(snap(80, false), 8 * GIB).recommendation!!.contains("does not guarantee"))
    }

    @Test fun unknown_battery_needs_confirmation_and_is_never_reported_as_ok() {
        val v = evaluateBattery(BatterySnapshot(null, null, null), 8 * GIB)
        assertEquals(BatteryLevel.UNKNOWN, v.level); assertTrue(v.canStart); assertTrue(v.needsConfirmation)
        assertEquals("unknown", v.batteryText); assertEquals("Charging status unknown", v.powerText)
        assertFalse(v.statusText == "OK")
    }

    @Test fun android_extras_are_converted_faithfully() {
        val s = batterySnapshotFrom(level = 42, scale = 100, status = BATTERY_STATUS_CHARGING, plugged = BATTERY_PLUGGED_AC)
        assertEquals(42, s.percent); assertEquals(true, s.charging); assertEquals(true, s.pluggedIn); assertEquals("AC charger", s.source)
        assertEquals(50, batterySnapshotFrom(1, 2, 3, 0).percent) // scale other than 100
        val dis = batterySnapshotFrom(80, 100, 3, 0)
        assertEquals(false, dis.charging); assertEquals(false, dis.pluggedIn); assertNull(dis.source)
        assertEquals(true, batterySnapshotFrom(100, 100, BATTERY_STATUS_FULL, BATTERY_PLUGGED_USB).charging)
        assertEquals("USB", batterySnapshotFrom(50, 100, 2, BATTERY_PLUGGED_USB).source)
    }

    @Test fun unreadable_android_extras_become_unknown_not_zero() {
        val s = batterySnapshotFrom(level = -1, scale = -1, status = -1, plugged = -1)
        assertNull(s.percent); assertNull(s.charging); assertNull(s.pluggedIn)
        assertNull(batterySnapshotFrom(50, 0, 3, 0).percent) // zero scale
        assertNull(batterySnapshotFrom(50, 100, 3, 0, present = false).percent) // no battery
        assertNull(batterySnapshotFrom(50, 100, 1, 0).charging) // BATTERY_STATUS_UNKNOWN
        assertEquals(100, batterySnapshotFrom(250, 100, 3, 0).percent) // clamped
    }

    // ---- the decision made immediately before starting, with a fresh reading

    @Test fun healthy_battery_starts_immediately() {
        assertEquals(StartDecision.START, checkBeforeStart(snap(80), GIB, null).decision)
    }

    @Test fun warning_range_asks_first_and_starts_only_after_confirmation() {
        assertEquals(StartDecision.ASK, checkBeforeStart(snap(20), GIB, null).decision)
        assertEquals(StartDecision.START, checkBeforeStart(snap(20), GIB, BatteryLevel.LOW).decision)
    }

    @Test fun cancelling_the_warning_means_nothing_is_confirmed_so_it_never_starts() {
        // Cancel = the UI drops the prompt and passes no confirmation; the next attempt asks again.
        assertEquals(StartDecision.ASK, checkBeforeStart(snap(20), GIB, null).decision)
        assertEquals(StartDecision.ASK, checkBeforeStart(snap(20), GIB, null).decision)
    }

    @Test fun critical_battery_blocks_even_after_a_confirmation() {
        val c = checkBeforeStart(snap(7), GIB, BatteryLevel.LOW)
        assertEquals(StartDecision.BLOCK, c.decision); assertEquals(BatteryLevel.CRITICAL, c.verdict.level)
        assertEquals(StartDecision.BLOCK, checkBeforeStart(snap(7), GIB, null).decision)
    }

    @Test fun battery_falling_while_the_dialog_is_open_is_caught_by_the_recheck() {
        // Confirmed at 20% (LOW); by the time the write would start the reading is 9%.
        assertEquals(StartDecision.BLOCK, checkBeforeStart(snap(9), GIB, BatteryLevel.LOW).decision)
    }

    @Test fun battery_changing_to_a_different_warning_level_asks_again() {
        assertEquals(StartDecision.ASK, checkBeforeStart(BatterySnapshot(null, null, null), GIB, BatteryLevel.LOW).decision)
    }

    @Test fun battery_recovering_after_the_prompt_starts_without_asking() {
        assertEquals(StartDecision.START, checkBeforeStart(snap(60, true), GIB, null).decision)
        assertEquals(StartDecision.START, checkBeforeStart(snap(60, true), GIB, BatteryLevel.LOW).decision)
    }

    @Test fun confirmed_unknown_battery_starts() {
        assertEquals(StartDecision.START, checkBeforeStart(BatterySnapshot(null, null, null), GIB, BatteryLevel.UNKNOWN).decision)
    }

    // ---- during an active write

    @Test fun low_battery_during_a_write_only_produces_a_notice() {
        assertNull(batteryDuringWriteNotice(snap(50)))
        val low = batteryDuringWriteNotice(snap(20))!!
        assertTrue(low.contains("continues"))
        val crit = batteryDuringWriteNotice(snap(5))!!
        assertTrue(crit.contains("will not stop the write by itself")); assertTrue(crit.contains("cancel"))
        assertNull(batteryDuringWriteNotice(BatterySnapshot(null, null, null)))
    }

    @Test fun wording_never_claims_the_check_prevents_corruption() {
        val all = listOf(5, 15, 80).flatMap { p -> val v = evaluateBattery(snap(p), 8 * GIB); listOf(v.message, v.recommendation.orEmpty()) } +
            evaluateBattery(BatterySnapshot(null, null, null)).message + batteryDuringWriteNotice(snap(5)).orEmpty()
        for (t in all) { assertFalse(t, t.lowercase().contains("prevent")); assertFalse(t, t.lowercase().contains("guarantees the write")) }
    }
}
