package com.patronhubdevs.bootforge.ui

import androidx.compose.material3.AlertDialog
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.unit.sp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.patronhubdevs.bootforge.BatteryLevel
import com.patronhubdevs.bootforge.MainViewModel
import com.patronhubdevs.bootforge.StartDecision
import com.patronhubdevs.bootforge.evaluateBattery

@Composable
internal fun batteryColor(level: BatteryLevel): Color = when (level) {
    BatteryLevel.OK -> Semantic.colors.success
    BatteryLevel.LOW, BatteryLevel.UNKNOWN -> Semantic.colors.warning
    BatteryLevel.CRITICAL -> MaterialTheme.colorScheme.error
}

/** Small battery indicator for the screens that confirm a destructive write. [operationBytes] only drives the charger tip. */
@Composable
internal fun BatteryPanel(vm: MainViewModel, operationBytes: Long) {
    val ui by vm.ui.collectAsStateWithLifecycle()
    val v = evaluateBattery(ui.battery, operationBytes)
    Panel("Battery") {
        Kv("Battery level", v.batteryText)
        Kv("Power", v.powerText)
        Kv("Safety check", v.statusText, batteryColor(v.level))
        v.recommendation?.let { Warning(it) }
        Text(
            "A low battery can interrupt a write if the phone shuts down. This check lowers that risk; it cannot prevent every cause of USB corruption.",
            color = MaterialTheme.colorScheme.onSurfaceVariant, fontSize = 13.sp,
        )
    }
}

/** The low-battery warning (continue or cancel) and the critical-battery block (acknowledge only). */
@Composable
internal fun BatteryDialog(vm: MainViewModel) {
    val ui by vm.ui.collectAsStateWithLifecycle()
    val p = ui.batteryPrompt ?: return
    val v = p.check.verdict
    val asking = p.check.decision == StartDecision.ASK
    val cancelButton: (@Composable () -> Unit)? =
        if (asking) ({ TextButton(onClick = vm::dismissBatteryPrompt) { Text("Cancel") } }) else null
    AlertDialog(
        onDismissRequest = vm::dismissBatteryPrompt,
        title = { Text(v.title) },
        text = {
            Text("${v.message}\n\nBattery: ${v.batteryText}\nPower: ${v.powerText}")
        },
        confirmButton = {
            if (asking) TextButton(onClick = vm::confirmBatteryWarning) { Text("Continue anyway") }
            else TextButton(onClick = vm::dismissBatteryPrompt) { Text("OK") }
        },
        dismissButton = cancelButton,
    )
}
