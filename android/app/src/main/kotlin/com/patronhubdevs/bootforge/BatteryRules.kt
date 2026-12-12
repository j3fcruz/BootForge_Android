package com.patronhubdevs.bootforge

/**
 * Battery safety policy for starting a USB write. Pure Kotlin: it takes numbers in and returns a decision, so the
 * thresholds are unit tested without Android. Android's real battery values are read in AndroidBattery.kt.
 *
 * A battery check lowers one risk (the phone shutting down mid-write). It does not prevent USB corruption in general.
 */
const val BATTERY_BLOCK_BELOW_PERCENT = 10
const val BATTERY_WARN_BELOW_PERCENT = 25

/** An operation moving at least this much data is "lengthy": a charger is recommended when it is not connected. */
const val LENGTHY_OPERATION_BYTES = 2L shl 30

/** Values of android.os.BatteryManager constants, kept here so the parser is testable. */
const val BATTERY_STATUS_CHARGING = 2
const val BATTERY_STATUS_FULL = 5
const val BATTERY_PLUGGED_AC = 1
const val BATTERY_PLUGGED_USB = 2
const val BATTERY_PLUGGED_WIRELESS = 4

enum class BatteryLevel { OK, LOW, CRITICAL, UNKNOWN }

/**
 * What the system reported. [percent] is null when the level could not be read. [pluggedIn] is whether external
 * power is connected; [charging] whether the battery is actually charging (or full). Either may be unknown.
 */
data class BatterySnapshot(
    val percent: Int?,
    val charging: Boolean?,
    val pluggedIn: Boolean?,
    val source: String? = null,
)

/** Turns the extras of the sticky ACTION_BATTERY_CHANGED broadcast into a snapshot. Anything unreadable stays unknown. */
fun batterySnapshotFrom(level: Int, scale: Int, status: Int, plugged: Int, present: Boolean = true): BatterySnapshot {
    val percent = if (present && level >= 0 && scale > 0) ((level.toLong() * 100) / scale).toInt().coerceIn(0, 100) else null
    val pluggedIn = if (plugged < 0) null else plugged != 0
    // Status 1 is BATTERY_STATUS_UNKNOWN and -1 means the extra was missing: both are "unknown", not "not charging".
    val charging = if (status <= 1) null else status == BATTERY_STATUS_CHARGING || status == BATTERY_STATUS_FULL
    val source = when {
        plugged and BATTERY_PLUGGED_AC != 0 -> "AC charger"
        plugged and BATTERY_PLUGGED_USB != 0 -> "USB"
        plugged and BATTERY_PLUGGED_WIRELESS != 0 -> "wireless charger"
        plugged > 0 -> "external power"
        else -> null
    }
    return BatterySnapshot(percent, charging, pluggedIn, source)
}

/** Source of battery information; the production one reads Android, tests supply their own. */
fun interface BatteryReader {
    fun read(): BatterySnapshot
}

data class BatteryVerdict(
    val level: BatteryLevel,
    /** False only for a critical level: a new write must not start. */
    val canStart: Boolean,
    /** True when the user must explicitly confirm before the write starts. */
    val needsConfirmation: Boolean,
    /** Short status for the indicator, for example "OK" or "LOW: confirmation required". */
    val statusText: String,
    val batteryText: String,
    val powerText: String,
    val title: String,
    val message: String,
    /** A gentle suggestion when nothing blocks the write, or null. */
    val recommendation: String?,
)

const val CHARGER_CAVEAT = "A connected charger does not guarantee that the phone can also power the USB drive."

fun levelFor(percent: Int?): BatteryLevel = when {
    percent == null -> BatteryLevel.UNKNOWN
    percent < BATTERY_BLOCK_BELOW_PERCENT -> BatteryLevel.CRITICAL
    percent < BATTERY_WARN_BELOW_PERCENT -> BatteryLevel.LOW
    else -> BatteryLevel.OK
}

fun powerText(s: BatterySnapshot): String = when {
    s.charging == true -> "Charging" + (s.source?.let { " ($it)" } ?: "")
    s.pluggedIn == true -> "External power connected, not charging" + (s.source?.let { " ($it)" } ?: "")
    s.charging == false || s.pluggedIn == false -> "Not charging (running on battery)"
    else -> "Charging status unknown"
}

/**
 * Applies the policy. [operationBytes] is the amount of data the operation will move (image size, or drive size for
 * a capacity test); it only decides whether to recommend a charger when nothing else is wrong.
 */
fun evaluateBattery(s: BatterySnapshot, operationBytes: Long = 0): BatteryVerdict {
    val level = levelFor(s.percent)
    val pct = s.percent
    val battery = pct?.let { "$it%" } ?: "unknown"
    val power = powerText(s)
    val onCharger = s.charging == true || s.pluggedIn == true
    return when (level) {
        BatteryLevel.CRITICAL -> BatteryVerdict(
            level, canStart = false, needsConfirmation = false,
            statusText = "CRITICAL: writing blocked", batteryText = battery, powerText = power,
            title = "Battery critically low",
            message = "The battery is at $pct%. Charge the phone before writing: an unexpected shutdown during a write can leave the USB drive unusable. " +
                "BootForge will not start a new write below $BATTERY_BLOCK_BELOW_PERCENT%." +
                (if (onCharger) " The phone is connected to power, but wait until the level has risen. $CHARGER_CAVEAT" else ""),
            recommendation = null,
        )
        BatteryLevel.LOW -> BatteryVerdict(
            level, canStart = true, needsConfirmation = true,
            statusText = "LOW: confirmation required", batteryText = battery, powerText = power,
            title = "Battery is low",
            message = "The battery is at $pct%. If the phone shuts down unexpectedly, the USB write can be interrupted and the drive left unusable. " +
                "Connect a charger before continuing." + (if (onCharger) " $CHARGER_CAVEAT" else "") +
                " You can still continue if you accept that risk.",
            recommendation = null,
        )
        BatteryLevel.UNKNOWN -> BatteryVerdict(
            level, canStart = true, needsConfirmation = true,
            statusText = "UNKNOWN: confirmation required", batteryText = battery, powerText = power,
            title = "Battery level unknown",
            message = "BootForge could not read the battery level, so it cannot check that there is enough charge. " +
                "If the phone shuts down during the write, the USB drive can be left unusable. Continue only if you know the phone has enough charge or power.",
            recommendation = null,
        )
        BatteryLevel.OK -> BatteryVerdict(
            level, canStart = true, needsConfirmation = false,
            statusText = "OK", batteryText = battery, powerText = power,
            title = "Battery OK", message = "The battery level is sufficient to start.",
            recommendation = if (!onCharger && s.charging != true && operationBytes >= LENGTHY_OPERATION_BYTES)
                "This is a long operation. Connecting a charger is recommended. $CHARGER_CAVEAT" else null,
        )
    }
}

enum class StartDecision { START, ASK, BLOCK }

/** The dialog the UI shows: a warning that needs confirmation, or a block. [kind] says which operation was requested. */
data class BatteryPrompt(val kind: OpKind, val check: StartCheck)

data class StartCheck(val decision: StartDecision, val verdict: BatteryVerdict)

/**
 * The decision made immediately before a write starts, from a fresh reading. [confirmedLevel] is the level the user
 * has just accepted in the warning dialog (null if no confirmation was given). A confirmation only covers the level it
 * was given for: if the reading has changed to a different warning level, the user is asked again, and if it has
 * become critical, the write is blocked.
 */
fun checkBeforeStart(s: BatterySnapshot, operationBytes: Long, confirmedLevel: BatteryLevel?): StartCheck {
    val v = evaluateBattery(s, operationBytes)
    val d = when {
        !v.canStart -> StartDecision.BLOCK
        v.needsConfirmation && confirmedLevel != v.level -> StartDecision.ASK
        else -> StartDecision.START
    }
    return StartCheck(d, v)
}

/** Shown on the progress screen while a write runs. Informational only: it never cancels or interrupts anything. */
fun batteryDuringWriteNotice(s: BatterySnapshot): String? = when (levelFor(s.percent)) {
    BatteryLevel.CRITICAL ->
        "Battery is critically low (${s.percent}%). BootForge will not stop the write by itself. Connect a charger now. " +
            "If the phone shuts down, the drive may be left unusable. You can cancel with the button below, which stops the write safely."
    BatteryLevel.LOW ->
        "Battery is low (${s.percent}%). The write continues. Connect a charger if you can."
    else -> null
}
