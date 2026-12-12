package com.patronhubdevs.bootforge

/**
 * Pure navigation model for the left navigation (sidebar on wide windows, drawer on phones).
 * No Android or Compose types, so every rule here is unit tested on the JVM.
 */
enum class NavSection(val title: String) { MAIN("MAIN"), TOOLS("TOOLS"), SYSTEM("SYSTEM") }

/** Icon keys; ui/Icons.kt draws them. */
enum class NavIcon { DASHBOARD, USB, DISC, WRITE, VERIFY, TOOLS, INSPECT, SPEED, SETTINGS, INFO, MENU }

enum class NavDestination(val label: String, val section: NavSection, val icon: NavIcon) {
    DASHBOARD("Dashboard", NavSection.MAIN, NavIcon.DASHBOARD),
    USB_DEVICES("USB Devices", NavSection.MAIN, NavIcon.USB),
    ISO_MANAGER("ISO Manager", NavSection.MAIN, NavIcon.DISC),
    WRITE_ISO("Write ISO", NavSection.MAIN, NavIcon.WRITE),
    VERIFICATION("Verification", NavSection.MAIN, NavIcon.VERIFY),
    TOOLS("Tools", NavSection.TOOLS, NavIcon.TOOLS),
    ISO_INSPECTOR("ISO Inspector", NavSection.TOOLS, NavIcon.INSPECT),
    SPEED_TEST("USB Speed Test", NavSection.TOOLS, NavIcon.SPEED),
    SETTINGS("Settings", NavSection.SYSTEM, NavIcon.SETTINGS),
    ABOUT("About BootForge", NavSection.SYSTEM, NavIcon.INFO),
}

/** Destinations grouped in display order. */
fun navSections(): List<Pair<NavSection, List<NavDestination>>> =
    NavSection.values().map { s -> s to NavDestination.values().filter { it.section == s } }

/** What the app knows when the user taps "Write ISO", so the tap always lands somewhere useful. */
data class WriteReadiness(val hasImage: Boolean, val imageWritable: Boolean?, val driveEligible: Boolean?)

/**
 * "Write ISO" opens the review step when everything is ready. Otherwise it opens the screen that fixes the
 * first missing piece: choose an image, see why the image cannot be written, or choose a drive.
 */
fun writeTarget(r: WriteReadiness): Screen = when {
    !r.hasImage -> Screen.Image
    r.imageWritable == false -> Screen.Analysis
    r.driveEligible != true -> Screen.Device
    else -> Screen.Analysis
}

fun targetScreen(dest: NavDestination, write: WriteReadiness): Screen = when (dest) {
    NavDestination.DASHBOARD -> Screen.Dashboard
    NavDestination.USB_DEVICES -> Screen.Device
    NavDestination.ISO_MANAGER -> Screen.Image
    NavDestination.WRITE_ISO -> writeTarget(write)
    NavDestination.VERIFICATION -> Screen.BootMedia
    NavDestination.TOOLS -> Screen.Tools
    NavDestination.ISO_INSPECTOR -> Screen.IsoInspector
    NavDestination.SPEED_TEST -> Screen.SpeedTest
    NavDestination.SETTINGS -> Screen.Settings
    NavDestination.ABOUT -> Screen.About
}

/** The navigation item to highlight for a screen. Every screen belongs to exactly one item. */
fun destinationFor(screen: Screen): NavDestination = when (screen) {
    Screen.Dashboard -> NavDestination.DASHBOARD
    Screen.Device -> NavDestination.USB_DEVICES
    Screen.Image -> NavDestination.ISO_MANAGER
    Screen.Analysis, Screen.Config, Screen.Advanced, Screen.Confirm, Screen.Progress, Screen.Report -> NavDestination.WRITE_ISO
    Screen.BootMedia -> NavDestination.VERIFICATION
    Screen.Tools, Screen.Checksum, Screen.Partitions, Screen.CapacityTest -> NavDestination.TOOLS
    Screen.IsoInspector -> NavDestination.ISO_INSPECTOR
    Screen.SpeedTest -> NavDestination.SPEED_TEST
    Screen.Settings, Screen.Diagnostics, Screen.Help -> NavDestination.SETTINGS
    Screen.About, Screen.Licenses -> NavDestination.ABOUT
}

/** Screens of the write flow, which a finished operation's report may interrupt. */
fun isWriteFlow(screen: Screen): Boolean = destinationFor(screen) == NavDestination.WRITE_ISO

/** Navigation is locked while an image write or capacity test runs: that screen owns the app until it ends. */
fun navigationLocked(op: OpStatus): Boolean = op == OpStatus.RUNNING

/**
 * Which screen to draw. A running operation always owns the screen. A finished one shows its report, except on
 * the Settings family of screens, and except when the user chose to look elsewhere ([postponedFor] equals that
 * operation's start time). A new operation has a different start time, so its report is never hidden.
 */
fun effectiveScreen(requested: Screen, op: OpStatus, opStartedAtMs: Long, postponedFor: Long): Screen = when {
    op == OpStatus.RUNNING -> Screen.Progress
    op != OpStatus.IDLE && requested != Screen.Diagnostics && requested != Screen.About &&
        requested != Screen.Settings && requested != Screen.Help && requested != Screen.Licenses && postponedFor != opStartedAtMs -> Screen.Report
    else -> requested
}

enum class NavLayout { DRAWER, SIDEBAR }

const val SIDEBAR_MIN_WIDTH_DP = 600
const val SIDEBAR_WIDTH_DP = 248

/** Phones get a drawer; tablets and wider windows get a persistent sidebar. */
fun navLayoutFor(windowWidthDp: Int): NavLayout = if (windowWidthDp >= SIDEBAR_MIN_WIDTH_DP) NavLayout.SIDEBAR else NavLayout.DRAWER

/** Dashboard cards sit in two columns only when the content area (window minus sidebar) is wide enough. */
fun dashboardColumns(windowWidthDp: Int): Int {
    val content = if (navLayoutFor(windowWidthDp) == NavLayout.SIDEBAR) windowWidthDp - SIDEBAR_WIDTH_DP else windowWidthDp
    return if (content >= 640) 2 else 1
}

/** Title for the top of a screen. */
fun screenTitle(screen: Screen, op: OperationState): String = when {
    screen == Screen.Progress && op.kind == OpKind.CAPACITY_TEST -> "Capacity test progress"
    screen == Screen.Report && op.kind == OpKind.CAPACITY_TEST -> "Capacity test result"
    screen == Screen.Progress && op.phase == 3 -> "Verification progress"
    screen == Screen.Progress -> "Writing progress"
    else -> when (screen) {
        Screen.Dashboard -> "Dashboard"
        Screen.Image -> "ISO Manager"
        Screen.Device -> "USB Devices"
        Screen.Analysis -> "Image analysis"
        Screen.Config -> "Boot configuration"
        Screen.Advanced -> "Advanced settings"
        Screen.Confirm -> "Confirm erase"
        Screen.Progress -> "Writing"
        Screen.Report -> "Operation report"
        Screen.Diagnostics -> "Diagnostics"
        Screen.About -> "About BootForge"
        Screen.Settings -> "Settings"
        Screen.Help -> "Help, limits and privacy"
        Screen.CapacityTest -> "Check drive capacity"
        Screen.Tools -> "Tools"
        Screen.IsoInspector -> "ISO Inspector"
        Screen.Checksum -> "ISO Checksum Verifier"
        Screen.SpeedTest -> "USB Speed Test"
        Screen.Partitions -> "USB Partition Inspector"
        Screen.BootMedia -> "Boot Media Verifier"
        Screen.Licenses -> "Open Source Licenses"
    }
}

/** Where Back goes from a screen. Sub-screens return to their parent; top-level screens return to the Dashboard. */
fun backTarget(screen: Screen): Screen = when (screen) {
    Screen.Licenses -> Screen.About
    Screen.About, Screen.Help, Screen.Diagnostics -> Screen.Settings
    Screen.Checksum, Screen.Partitions, Screen.CapacityTest -> Screen.Tools
    else -> Screen.Dashboard
}
