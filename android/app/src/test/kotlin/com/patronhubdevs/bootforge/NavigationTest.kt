package com.patronhubdevs.bootforge

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class NavigationTest {
    private val ready = WriteReadiness(hasImage = true, imageWritable = true, driveEligible = true)

    @Test fun spec_items_exist_in_the_required_sections_and_order() {
        val got = navSections().map { (s, items) -> s.title to items.map { it.label } }
        assertEquals(
            listOf(
                "MAIN" to listOf("Dashboard", "USB Devices", "ISO Manager", "Write ISO", "Verification"),
                "TOOLS" to listOf("Tools", "ISO Inspector", "USB Speed Test"),
                "SYSTEM" to listOf("Settings", "About BootForge"),
            ),
            got,
        )
    }

    @Test fun no_destination_is_duplicated_and_every_item_has_its_own_icon() {
        val labels = NavDestination.values().map { it.label }
        assertEquals(labels.size, labels.toSet().size)
        val icons = NavDestination.values().map { it.icon }
        assertEquals(icons.size, icons.toSet().size)
        // Two items must never open the same screen: that would be a duplicated destination.
        val targets = NavDestination.values().filter { it != NavDestination.WRITE_ISO }.map { targetScreen(it, ready) }
        assertEquals(targets.size, targets.toSet().size)
    }

    @Test fun every_screen_highlights_exactly_one_item_and_every_item_reaches_a_screen_that_highlights_it() {
        for (s in Screen.values()) destinationFor(s) // total: throws on a missing case at compile time
        for (d in NavDestination.values()) {
            val screen = targetScreen(d, ready)
            assertEquals("tapping ${d.label} must highlight ${d.label}", d, destinationFor(screen))
        }
    }

    @Test fun every_screen_has_a_title() {
        for (s in Screen.values()) assertTrue(screenTitle(s, OperationState()).isNotBlank())
    }

    @Test fun write_iso_lands_on_the_first_missing_piece() {
        assertEquals(Screen.Image, writeTarget(WriteReadiness(false, null, null)))
        assertEquals(Screen.Analysis, writeTarget(WriteReadiness(true, false, null))) // shows why the image cannot be written
        assertEquals(Screen.Device, writeTarget(WriteReadiness(true, true, null)))
        assertEquals(Screen.Device, writeTarget(WriteReadiness(true, true, false)))
        assertEquals(Screen.Analysis, writeTarget(ready))
        // Whatever it chooses must still belong to the Write ISO item or the item for the fix.
        assertEquals(NavDestination.WRITE_ISO, destinationFor(Screen.Confirm))
    }

    @Test fun layout_is_a_drawer_on_phones_and_a_sidebar_from_600dp() {
        assertEquals(NavLayout.DRAWER, navLayoutFor(360))
        assertEquals(NavLayout.DRAWER, navLayoutFor(599))
        assertEquals(NavLayout.SIDEBAR, navLayoutFor(600))
        assertEquals(NavLayout.SIDEBAR, navLayoutFor(1024))
    }

    @Test fun dashboard_uses_two_columns_only_when_the_content_area_is_wide_enough() {
        assertEquals(1, dashboardColumns(360))
        assertEquals(1, dashboardColumns(600)) // 352 dp of content next to the sidebar
        assertEquals(1, dashboardColumns(800)) // 552 dp
        assertEquals(2, dashboardColumns(900)) // 652 dp
        assertEquals(2, dashboardColumns(1280))
    }

    @Test fun navigation_is_locked_only_while_an_operation_runs() {
        assertTrue(navigationLocked(OpStatus.RUNNING))
        for (s in OpStatus.values().filter { it != OpStatus.RUNNING }) assertFalse(navigationLocked(s))
    }

    @Test fun running_operation_owns_the_screen_and_a_finished_one_shows_its_report() {
        assertEquals(Screen.Progress, effectiveScreen(Screen.Dashboard, OpStatus.RUNNING, 5, -1))
        assertEquals(Screen.Report, effectiveScreen(Screen.Dashboard, OpStatus.INTERRUPTED, 5, -1)) // recovery notice after a crash
        assertEquals(Screen.Report, effectiveScreen(Screen.Image, OpStatus.SUCCEEDED, 5, -1))
        assertEquals(Screen.Dashboard, effectiveScreen(Screen.Dashboard, OpStatus.IDLE, 0, -1))
        for (s in listOf(Screen.Diagnostics, Screen.About, Screen.Settings, Screen.Help)) {
            assertEquals(s, effectiveScreen(s, OpStatus.FAILED, 5, -1))
        }
    }

    @Test fun postponing_a_report_hides_only_that_operations_report() {
        assertEquals(Screen.Tools, effectiveScreen(Screen.Tools, OpStatus.SUCCEEDED, 5, 5))
        // A new operation has a different start time, so its report is never hidden by the old postponement.
        assertEquals(Screen.Report, effectiveScreen(Screen.Tools, OpStatus.SUCCEEDED, 9, 5))
        assertEquals(Screen.Progress, effectiveScreen(Screen.Tools, OpStatus.RUNNING, 5, 5))
    }

    @Test fun back_goes_to_the_parent() {
        assertEquals(Screen.Settings, backTarget(Screen.About))
        assertEquals(Screen.Settings, backTarget(Screen.Help))
        assertEquals(Screen.Tools, backTarget(Screen.Checksum))
        assertEquals(Screen.Tools, backTarget(Screen.Partitions))
        assertEquals(Screen.Dashboard, backTarget(Screen.Device))
        assertEquals(Screen.Dashboard, backTarget(Screen.IsoInspector))
    }

    @Test fun licenses_screen_belongs_to_about_and_returns_to_it() {
        assertEquals(NavDestination.ABOUT, destinationFor(Screen.Licenses))
        assertEquals(Screen.About, backTarget(Screen.Licenses))
        // Like About, it stays reachable while a finished operation's report is pending.
        assertEquals(Screen.Licenses, effectiveScreen(Screen.Licenses, OpStatus.FAILED, 5, -1))
    }

    @Test fun write_flow_membership() {
        assertTrue(isWriteFlow(Screen.Confirm)); assertTrue(isWriteFlow(Screen.Report)); assertTrue(isWriteFlow(Screen.Progress))
        assertFalse(isWriteFlow(Screen.Tools)); assertFalse(isWriteFlow(Screen.Dashboard))
    }
}
