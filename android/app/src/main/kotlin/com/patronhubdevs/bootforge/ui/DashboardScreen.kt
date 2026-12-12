package com.patronhubdevs.bootforge.ui

import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material3.Button
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.patronhubdevs.bootforge.DashboardCard
import com.patronhubdevs.bootforge.DashboardInput
import com.patronhubdevs.bootforge.DriveFacts
import com.patronhubdevs.bootforge.FindingLevel
import com.patronhubdevs.bootforge.ImageFacts
import com.patronhubdevs.bootforge.MainViewModel
import com.patronhubdevs.bootforge.NavDestination
import com.patronhubdevs.bootforge.NavIcon
import com.patronhubdevs.bootforge.OperationRepository
import com.patronhubdevs.bootforge.WriteReadiness
import com.patronhubdevs.bootforge.buildDashboard
import com.patronhubdevs.bootforge.compatibilityText
import com.patronhubdevs.bootforge.compatibilityLevel
import com.patronhubdevs.bootforge.targetScreen
import com.patronhubdevs.bootforge.usbIdText

@Composable
internal fun levelColor(level: FindingLevel): Color = when (level) {
    FindingLevel.OK -> Semantic.colors.success
    FindingLevel.WARNING -> Semantic.colors.warning
    FindingLevel.ERROR -> MaterialTheme.colorScheme.error
    FindingLevel.INFO -> MaterialTheme.colorScheme.onSurface
}

internal fun compatibilityLabel(level: String): String = compatibilityText(level)

@Composable
internal fun compatibilityColor(level: String): Color = levelColor(compatibilityLevel(level))

@Composable
private fun InfoCard(card: DashboardCard, icon: NavIcon, modifier: Modifier = Modifier) {
    Column(modifier) {
        Panel {
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.SpaceBetween) {
                Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.weight(1f, fill = false)) {
                    AppIcon(icon, MaterialTheme.colorScheme.primary, Modifier.size(20.dp))
                    Text(
                        card.title, color = MaterialTheme.colorScheme.primary, style = MaterialTheme.typography.titleSmall,
                        modifier = Modifier.padding(start = Spacing.sm).semantics { heading() },
                    )
                }
                card.status?.let { StatusChip(it.text, levelColor(it.level)) }
            }
            card.rows.forEach { Kv(it.label, it.value, levelColor(it.level).let { c -> if (it.level == FindingLevel.INFO) MaterialTheme.colorScheme.onSurface else c }) }
            card.note?.let { Text(it, color = MaterialTheme.colorScheme.onSurfaceVariant, fontSize = 13.sp) }
        }
    }
}

@Composable
private fun QuickAction(label: String, icon: NavIcon, primary: Boolean, modifier: Modifier, onClick: () -> Unit) {
    val content: @Composable () -> Unit = {
        AppIcon(icon, if (primary) MaterialTheme.colorScheme.onPrimary else MaterialTheme.colorScheme.primary, Modifier.size(18.dp))
        Text(label, modifier = Modifier.padding(start = Spacing.sm))
    }
    if (primary) Button(onClick = onClick, modifier = modifier.heightIn(min = Spacing.minTouch)) { content() }
    else OutlinedButton(onClick = onClick, modifier = modifier.heightIn(min = Spacing.minTouch)) { content() }
}

/**
 * The overview screen. Every value comes from the same state the other screens use (USB scan, drive probe, image
 * analysis, operation record, Boot Media Verifier result). Nothing is sample data; an absent value is shown as absent.
 */
@Composable
internal fun DashboardScreen(vm: MainViewModel, columns: Int) {
    val ui by vm.ui.collectAsStateWithLifecycle()
    val op by OperationRepository.state.collectAsStateWithLifecycle()
    val picker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri -> if (uri != null) vm.pickImage(uri) }

    val model = buildDashboard(
        DashboardInput(
            engineError = ui.engineError,
            usbDeviceCount = ui.devices.size,
            usbSupportedCount = ui.devices.count { it.supported },
            driveSelected = ui.selected != null,
            driveLabel = ui.selected?.label,
            drive = ui.probe?.let { DriveFacts("${it.vendor} ${it.model}".trim(), it.capacityBytes, it.connection, usbIdText(it.vendorId, it.productId), it.eligible, it.ineligibleReason) },
            imageName = ui.imageName,
            image = ui.analysis?.let {
                ImageFacts(it.sizeBytes, it.compatibility, it.classification?.mediaClass, it.classification?.family, it.classification?.confidence, it.profile, it.executable)
            },
            op = op,
            mediaCheck = ui.bootCheckRun.result,
        ),
    )
    val write = WriteReadiness(ui.imageUri != null, ui.analysis?.executable, ui.probe?.eligible)

    ui.engineError?.let { Warning("Engine unavailable: $it. Media creation is disabled.", MaterialTheme.colorScheme.error) }

    if (model.canViewReport) {
        Panel("An operation has finished") {
            Text("Its report is waiting.", color = MaterialTheme.colorScheme.onSurfaceVariant)
            Button(onClick = vm::showReport, modifier = Modifier.heightIn(min = Spacing.minTouch)) { Text("View report") }
        }
    }

    // Quick actions: two per row on phones, four across when the content area is wide.
    val actions = listOf<Triple<String, NavIcon, () -> Unit>>(
        Triple("Select ISO", NavIcon.DISC) { picker.launch(arrayOf("*/*")) },
        Triple("Write USB", NavIcon.WRITE) { vm.navigate(targetScreen(NavDestination.WRITE_ISO, write)) },
        Triple("Inspect ISO", NavIcon.INSPECT) { vm.navigate(targetScreen(NavDestination.ISO_INSPECTOR, write)) },
        Triple("Verify USB", NavIcon.VERIFY) { vm.navigate(targetScreen(NavDestination.VERIFICATION, write)) },
    )
    Text("Quick actions", color = MaterialTheme.colorScheme.onSurfaceVariant, style = MaterialTheme.typography.labelLarge, modifier = Modifier.semantics { heading() })
    actions.chunked(if (columns == 2) 4 else 2).forEach { row ->
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(Spacing.md)) {
            row.forEach { (label, icon, onClick) ->
                QuickAction(label, icon, primary = label == "Write USB" && model.canWrite, modifier = Modifier.weight(1f), onClick = onClick)
            }
        }
    }
    model.readiness?.let { Text(it, color = MaterialTheme.colorScheme.onSurfaceVariant, style = MaterialTheme.typography.bodySmall) }

    val cards = listOf(
        model.usb to NavIcon.USB, model.device to NavIcon.USB, model.iso to NavIcon.DISC,
        model.lastOperation to NavIcon.WRITE, model.verification to NavIcon.VERIFY,
    )
    if (columns == 2) {
        cards.chunked(2).forEach { pair ->
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(Spacing.md), verticalAlignment = Alignment.Top) {
                pair.forEach { (c, i) -> InfoCard(c, i, Modifier.weight(1f)) }
                if (pair.size == 1) Spacer(Modifier.weight(1f))
            }
        }
    } else {
        cards.forEach { (c, i) -> InfoCard(c, i, Modifier.fillMaxWidth()) }
    }
}
