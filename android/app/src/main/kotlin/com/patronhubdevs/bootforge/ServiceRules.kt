package com.patronhubdevs.bootforge

/**
 * Pure decisions used by [WriteService] and [MainActivity], kept free of Android types so the rules that
 * protect a running write can be unit tested on the JVM.
 */

/**
 * A start request that is refused must only tear the service down when no write is in progress.
 * If a write is already running, stopping the service would remove its foreground protection and let the
 * system kill the process in the middle of a destructive write.
 */
fun refusalMayStopService(writeInProgress: Boolean): Boolean = !writeInProgress

/**
 * The notification permission prompt is shown once, when the screen is first created, and only if the
 * permission exists on this Android version and is not already granted. It is not repeated when the
 * screen is recreated (rotation, theme change, process restore).
 */
fun shouldAskNotificationPermission(sdkInt: Int, granted: Boolean, restoredInstance: Boolean): Boolean =
    sdkInt >= 33 && !granted && !restoredInstance
