package com.patronhubdevs.bootforge

import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.os.BatteryManager

/** Converts the sticky ACTION_BATTERY_CHANGED intent into a snapshot. Needs no permission. */
fun batterySnapshotOf(i: Intent?): BatterySnapshot {
    if (i == null) return BatterySnapshot(null, null, null)
    return batterySnapshotFrom(
        level = i.getIntExtra(BatteryManager.EXTRA_LEVEL, -1),
        scale = i.getIntExtra(BatteryManager.EXTRA_SCALE, -1),
        status = i.getIntExtra(BatteryManager.EXTRA_STATUS, -1),
        plugged = i.getIntExtra(BatteryManager.EXTRA_PLUGGED, -1),
        present = i.getBooleanExtra(BatteryManager.EXTRA_PRESENT, true),
    )
}

/** Production reader: asks Android for the current battery state every time it is called. */
class AndroidBatteryReader(private val context: Context) : BatteryReader {
    override fun read(): BatterySnapshot =
        batterySnapshotOf(runCatching { context.registerReceiver(null, IntentFilter(Intent.ACTION_BATTERY_CHANGED)) }.getOrNull())
}
