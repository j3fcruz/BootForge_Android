package com.patronhubdevs.bootforge.ui

import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Slider
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.compose.runtime.produceState
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.patronhubdevs.bootforge.DeviceEntry
import com.patronhubdevs.bootforge.MainViewModel
import com.patronhubdevs.bootforge.NativeBridge
import com.patronhubdevs.bootforge.OpStatus
import com.patronhubdevs.bootforge.OperationRepository
import com.patronhubdevs.bootforge.Screen
import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.net.Uri
import androidx.compose.foundation.Image
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.draw.clip
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextDecoration
import com.patronhubdevs.bootforge.BuildConfig
import com.patronhubdevs.bootforge.Publisher
import com.patronhubdevs.bootforge.R
import com.patronhubdevs.bootforge.buildAboutModel
import com.patronhubdevs.bootforge.safeHttpsUrl
import androidx.core.content.pm.PackageInfoCompat
import com.patronhubdevs.bootforge.CAPACITY_FULL
import com.patronhubdevs.bootforge.BatteryLevel
import com.patronhubdevs.bootforge.batteryDuringWriteNotice
import com.patronhubdevs.bootforge.levelFor
import com.patronhubdevs.bootforge.usbIdText
import com.patronhubdevs.bootforge.CAPACITY_QUICK
import com.patronhubdevs.bootforge.CapacityVerdict
import com.patronhubdevs.bootforge.OpKind
import com.patronhubdevs.bootforge.capacityDriveState
import com.patronhubdevs.bootforge.capacityEstimateText
import com.patronhubdevs.bootforge.capacityExplanation
import com.patronhubdevs.bootforge.capacityPhaseLabel
import com.patronhubdevs.bootforge.capacityVerdictOf
import com.patronhubdevs.bootforge.formatSize
import com.patronhubdevs.bootforge.Completion
import com.patronhubdevs.bootforge.ReportInput
import com.patronhubdevs.bootforge.buildDiagnosticReport
import com.patronhubdevs.bootforge.classificationSummary
import com.patronhubdevs.bootforge.completionOf
import com.patronhubdevs.bootforge.VERIFICATION_NOTE
import com.patronhubdevs.bootforge.environmentsLine
import com.patronhubdevs.bootforge.readinessHint
import com.patronhubdevs.bootforge.firmwareLines
import com.patronhubdevs.bootforge.missingStrategyLines
import com.patronhubdevs.bootforge.writeVerdict
import com.patronhubdevs.bootforge.explain
import com.patronhubdevs.bootforge.formatDuration
import com.patronhubdevs.bootforge.formatRate
import com.patronhubdevs.bootforge.isGood
import com.patronhubdevs.bootforge.percentText
import com.patronhubdevs.bootforge.transferStats
import kotlinx.coroutines.delay
import java.util.Locale

fun humanBytes(n: Long): String {
    val u = arrayOf("B", "KiB", "MiB", "GiB", "TiB")
    var v = n.toDouble(); var i = 0
    while (v >= 1024 && i < u.lastIndex) { v /= 1024; i++ }
    return if (i == 0) "$n B" else String.format(Locale.US, "%.1f %s", v, u[i])
}

@Composable
internal fun Panel(title: String? = null, content: @Composable () -> Unit) {
    Card(
        Modifier.fillMaxWidth(),
        colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surface),
        border = BorderStroke(1.dp, MaterialTheme.colorScheme.outline),
    ) {
        Column(Modifier.padding(Spacing.lg), verticalArrangement = Arrangement.spacedBy(6.dp)) {
            if (title != null) {
                Text(title, color = MaterialTheme.colorScheme.primary, style = MaterialTheme.typography.titleSmall, modifier = Modifier.semantics { heading() })
            }
            content()
        }
    }
}

@Composable
internal fun Kv(k: String, v: String, valueColor: Color = MaterialTheme.colorScheme.onSurface) {
    // Both sides may wrap. Neither can push the other out of the row, however long the label or value is.
    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
        Text(k, color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.weight(1f, fill = false))
        Text(v, color = valueColor, textAlign = TextAlign.End, modifier = Modifier.weight(1f, fill = false).padding(start = Spacing.lg))
    }
}

@Composable
internal fun Warning(text: String, color: Color = Semantic.colors.warning) = Text("• $text", color = color, style = MaterialTheme.typography.bodyMedium)

/** Status as text inside an outlined chip, so it never relies on colour alone. */
@Composable
internal fun StatusChip(text: String, color: Color) {
    Surface(shape = RoundedCornerShape(50), color = Color.Transparent, border = BorderStroke(1.dp, color)) {
        Text(text, color = color, style = MaterialTheme.typography.labelSmall, modifier = Modifier.padding(horizontal = Spacing.sm, vertical = Spacing.xs))
    }
}

/** A panel heading with a step number, as in the dashboard flow. */
@Composable
internal fun PanelHeader(step: Int, title: String, chip: String?, chipColor: Color) {
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.SpaceBetween) {
        Text("$step · $title", color = MaterialTheme.colorScheme.primary, style = MaterialTheme.typography.titleSmall, modifier = Modifier.semantics { heading() })
        if (chip != null) StatusChip(chip, chipColor)
    }
}

@Composable
private fun Nav(vm: MainViewModel, next: Screen, label: String = "Continue", enabled: Boolean = true) {
    Row(horizontalArrangement = Arrangement.spacedBy(12.dp), modifier = Modifier.fillMaxWidth()) {
        OutlinedButton(onClick = { vm.go(Screen.Dashboard) }, modifier = Modifier.heightIn(min = Spacing.minTouch)) { Text("Dashboard") }
        Button(onClick = { vm.go(next) }, enabled = enabled, modifier = Modifier.heightIn(min = Spacing.minTouch)) { Text(label) }
    }
}

@Composable
internal fun SettingsScreen(vm: MainViewModel) {
    Panel {
        SettingsEntry("Help, limits and privacy", "Supported formats, USB requirements, limits, safety and troubleshooting") { vm.go(Screen.Help) }
        SettingsEntry("Diagnostics", "Review and share a diagnostic report") { vm.go(Screen.Diagnostics) }
        SettingsEntry("About", "Version, publisher and what's new") { vm.go(Screen.About) }
    }
    OutlinedButton(onClick = { vm.go(Screen.Dashboard) }) { Text("Back") }
}

@Composable
private fun SettingsEntry(title: String, subtitle: String, onClick: () -> Unit) {
    Column(
        Modifier.fillMaxWidth().heightIn(min = 56.dp).clickable(onClickLabel = "Open $title", role = Role.Button, onClick = onClick).padding(vertical = 8.dp),
    ) {
        Text(title, fontWeight = FontWeight.Medium)
        Text(subtitle, color = MaterialTheme.colorScheme.onSurfaceVariant, fontSize = 13.sp)
    }
}

@Composable
internal fun HelpScreen(vm: MainViewModel) {
    Panel("Supported formats") {
        Kv("Hybrid ISO / raw disk image (.iso, .img)", "raw write")
        Kv("Windows install ISO, files < 4 GiB", "UEFI only, boot untested")
        Kv("Debian-family live/installer ISO", "UEFI only, boot untested")
        Kv("Windows install.wim >= 4 GiB", "NOT supported")
        Kv("NTFS / UEFI:NTFS, legacy BIOS boot media", "NOT supported")
        Kv("Other non-hybrid ISOs", "refused")
    }
    Panel("USB requirements") {
        Text("• A USB OTG adapter or a phone USB-C port that supports host mode.", color = MaterialTheme.colorScheme.onSurfaceVariant, fontSize = 14.sp)
        Text("• A drive that uses USB Mass Storage Bulk-Only Transport. UAS-only drives are not supported.", color = MaterialTheme.colorScheme.onSurfaceVariant, fontSize = 14.sp)
        Text("• To write an image: a drive that reports a unique serial number. Drives without one are refused for writing, because they cannot be told apart reliably. The capacity check still accepts them.", color = MaterialTheme.colorScheme.onSurfaceVariant, fontSize = 14.sp)
        Text("• The drive's write-protect switch (if any) must be off. A drive that reports write protection is refused.", color = MaterialTheme.colorScheme.onSurfaceVariant, fontSize = 14.sp)
    }
    Panel("Limits") {
        Text("• One write at a time. The write is never resumed automatically after an interruption.", color = MaterialTheme.colorScheme.onSurfaceVariant, fontSize = 14.sp)
        Text("• Extracted media uses one FAT32 partition of up to 256 GiB.", color = MaterialTheme.colorScheme.onSurfaceVariant, fontSize = 14.sp)
        Text("• Verification compares what was read back from the drive with the source. It cannot prove a computer will boot the drive.", color = MaterialTheme.colorScheme.onSurfaceVariant, fontSize = 14.sp)
        Text("• Reported capacity is what the drive claims; counterfeit drives can claim more than they have. Verification of a write only covers the part that was written. \"Check USB drive capacity\" on the home screen tests the whole drive.", color = MaterialTheme.colorScheme.onSurfaceVariant, fontSize = 14.sp)
        Text("• The capacity check measures whether a drive stores the size it reports. It cannot prove that a brand is genuine, a quick test can miss some fakes, and a failing genuine drive can fail it. It erases the drive.", color = MaterialTheme.colorScheme.onSurfaceVariant, fontSize = 14.sp)
    }
    Panel("Safety") {
        Text("Writing ERASES the whole selected drive. BootForge shows the drive's identity and requires you to type a confirmation phrase. Check that it is the right drive. Never unplug the drive while writing.", color = Semantic.colors.warning, fontSize = 14.sp)
    }
    Panel("Troubleshooting") {
        Text("• Drive not listed: try another OTG adapter, cable or port; then tap Rescan. Unsupported drives show the reason.", color = MaterialTheme.colorScheme.onSurfaceVariant, fontSize = 14.sp)
        Text("• Permission prompt missing: unplug and reconnect the drive, then select it again.", color = MaterialTheme.colorScheme.onSurfaceVariant, fontSize = 14.sp)
        Text("• Write failed or verification failed: do not use the drive as boot media. Try another port or cable, then write again from the start.", color = MaterialTheme.colorScheme.onSurfaceVariant, fontSize = 14.sp)
        Text("• Still stuck: open Diagnostics, review the report and share it deliberately.", color = MaterialTheme.colorScheme.onSurfaceVariant, fontSize = 14.sp)
    }
    Panel("Privacy") {
        Text("BootForge works offline. It has no accounts, telemetry, advertising, cloud or AI services, and needs no root. Images are read only through the file you pick; nothing is uploaded. The diagnostic report is shared only when you choose to share it, and omits the drive serial number and image name.", color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
    OutlinedButton(onClick = { vm.go(Screen.Settings) }) { Text("Back") }
}

/** Opens an https URL in the device's default browser. False if the URL is unsafe or no browser exists. */
private fun openInBrowser(context: Context, url: String): Boolean {
    val safe = safeHttpsUrl(url) ?: return false
    val intent = Intent(Intent.ACTION_VIEW, Uri.parse(safe)).addCategory(Intent.CATEGORY_BROWSABLE)
    return try { context.startActivity(intent); true } catch (e: ActivityNotFoundException) { false }
}

@Composable
private fun LinkRow(label: String, url: String) {
    val context = LocalContext.current
    var failed by remember { mutableStateOf(false) }
    Column {
        Column(
            Modifier.fillMaxWidth().heightIn(min = 48.dp)
                .clickable(onClickLabel = "Open $label in your browser", role = Role.Button) { failed = !openInBrowser(context, url) }
                .padding(vertical = 6.dp),
            verticalArrangement = Arrangement.Center,
        ) {
            Text(label, color = MaterialTheme.colorScheme.onSurfaceVariant, fontSize = 13.sp)
            Text(url, color = MaterialTheme.colorScheme.primary, textDecoration = TextDecoration.Underline)
        }
        if (failed) Text("No browser app is available to open this link.", color = Semantic.colors.warning, fontSize = 13.sp)
    }
}

@Composable
internal fun AboutScreen(vm: MainViewModel) {
    val context = LocalContext.current
    // Every value is read from the running system or the build, never typed in.
    val about = remember(context) {
        val pm = context.packageManager
        val info = runCatching { pm.getPackageInfo(context.packageName, 0) }.getOrNull()
        buildAboutModel(
            appName = context.applicationInfo.loadLabel(pm).toString(),
            versionName = info?.versionName,
            versionCode = info?.let { PackageInfoCompat.getLongVersionCode(it) },
            buildType = BuildConfig.BUILD_TYPE,
            applicationId = context.packageName,
            androidRelease = android.os.Build.VERSION.RELEASE,
            apiLevel = android.os.Build.VERSION.SDK_INT,
            engineVersion = if (NativeBridge.available) runCatching { NativeBridge.nativeVersion() }.getOrNull() else null,
            year = java.util.Calendar.getInstance().get(java.util.Calendar.YEAR),
        )
    }
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(16.dp)) {
        Image(
            painter = painterResource(R.drawable.bootforge_logo),
            contentDescription = "${about.appName} logo",
            modifier = Modifier.size(88.dp).clip(RoundedCornerShape(20.dp)),
        )
        Column {
            Text(about.appName, fontSize = 22.sp, fontWeight = FontWeight.SemiBold)
            Text("Version ${about.versionName} (build ${about.buildNumber})", color = MaterialTheme.colorScheme.onSurfaceVariant)
            Text(Publisher.TAGLINE, color = MaterialTheme.colorScheme.primary, fontSize = 12.sp, fontWeight = FontWeight.Medium)
        }
    }
    Panel("Application information") {
        Kv("Application", about.appName)
        Kv("Version", about.versionName)
        Kv("Build number", about.buildNumber)
        Kv("Build type", about.buildType)
        Kv("Publisher", about.publisher)
        Kv("Package name", about.applicationId)
    }
    Panel("Device information") {
        Kv("Android version", "${about.androidRelease} (API ${about.apiLevel})")
    }
    about.engineVersion?.let {
        Panel("Technology") { Kv("BootForge engine (Rust)", it) }
    }
    Panel("What's new in ${about.versionName}") {
        val notes = about.whatsNew
        if (notes == null) {
            Text("No release notes are bundled for this version.", color = MaterialTheme.colorScheme.onSurfaceVariant)
        } else {
            notes.sections().forEach { (title, items) ->
                Text(title, fontWeight = FontWeight.Medium)
                items.forEach { Text("• $it", color = MaterialTheme.colorScheme.onSurfaceVariant, fontSize = 14.sp) }
            }
        }
    }
    about.productWebsite?.let { url ->
        Panel("Official Product Website") { LinkRow(about.appName, url) }
    }
    Panel("Official Publisher Website") {
        Kv("Publisher", about.publisher)
        LinkRow(Publisher.WEBSITE_LABEL, about.publisherWebsite)
    }
    Text(about.copyright, color = MaterialTheme.colorScheme.onSurfaceVariant, fontSize = 12.sp, textAlign = TextAlign.Center, modifier = Modifier.fillMaxWidth())
    OutlinedButton(onClick = { vm.go(Screen.Licenses) }, modifier = Modifier.fillMaxWidth().heightIn(min = Spacing.minTouch)) { Text("Open Source Licenses") }
    OutlinedButton(onClick = { vm.go(Screen.Settings) }) { Text("Back") }
}

@Composable
internal fun ImageScreen(vm: MainViewModel) {
    val ui by vm.ui.collectAsStateWithLifecycle()
    val launcher = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        if (uri != null) vm.pickImage(uri)
    }
    Button(onClick = { launcher.launch(arrayOf("*/*")) }, modifier = Modifier.fillMaxWidth()) { Text("Browse files") }
    if (ui.busy) { Text("Inspecting image…", color = MaterialTheme.colorScheme.onSurfaceVariant); LinearProgressIndicator(Modifier.fillMaxWidth()) }
    ui.analysisError?.let { Warning(it, MaterialTheme.colorScheme.error) }
    if (ui.analysis != null) Nav(vm, Screen.Device, "Choose drive")
}

@Composable
internal fun DeviceScreen(vm: MainViewModel) {
    val ui by vm.ui.collectAsStateWithLifecycle()
    Text("Connect the drive through a USB OTG adapter. Only USB Mass Storage (Bulk-Only) drives are supported.", color = MaterialTheme.colorScheme.onSurfaceVariant)
    OutlinedButton(onClick = vm::refreshDevices) { Text("Rescan") }
    if (ui.devices.isEmpty()) Text("No USB devices detected.", color = MaterialTheme.colorScheme.onSurfaceVariant)
    ui.devices.forEach { d -> DeviceRow(d, d.deviceName == ui.selected?.deviceName) { vm.selectDevice(d) } }
    if (ui.busy) LinearProgressIndicator(Modifier.fillMaxWidth())
    ui.probeError?.let { Warning(it, MaterialTheme.colorScheme.error) }
    ui.probe?.let { p ->
        Panel("Detected drive") {
            Kv("Manufacturer", p.vendor.ifBlank { "unknown" })
            Kv("Model", p.model.ifBlank { "unknown" })
            Kv("Serial", p.serial ?: "not reported")
            Kv("USB ID (vendor:product)", usbIdText(p.vendorId, p.productId))
            Kv("Reported capacity", humanBytes(p.capacityBytes))
            val connected = ui.devices.any { it.deviceName == ui.selected?.deviceName }
            Kv("Connection status", if (connected) "connected" else "DISCONNECTED", if (connected) Semantic.colors.success else MaterialTheme.colorScheme.error)
            Kv("Write protection", when (p.writeProtected) { true -> "ON (drive refuses writes)"; false -> "off"; null -> "not reported by the drive" },
                if (p.writeProtected == true) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurface)
            Kv("Block size", "${p.blockSize} B")
            Kv("Connection", p.connection.uppercase())
            if (!p.eligible) Warning("This drive cannot be used: ${p.ineligibleReason ?: "refused by the safety policy"}", MaterialTheme.colorScheme.error)
            Text("Capacity is what the drive reports. Usable space depends on the creation method and cannot be proven before writing; verification reads back what was written.", color = MaterialTheme.colorScheme.onSurfaceVariant, fontSize = 13.sp)
            if (!p.syncCacheSupported) Warning("Drive does not support cache flush; writes are committed on completion only.")
        }
        if (ui.analysis != null) Nav(vm, Screen.Analysis, "Review", enabled = p.eligible)
        else Row(horizontalArrangement = Arrangement.spacedBy(Spacing.md)) {
            OutlinedButton(onClick = { vm.go(Screen.Tools) }, modifier = Modifier.heightIn(min = Spacing.minTouch)) { Text("Tools") }
            OutlinedButton(onClick = { vm.go(Screen.CapacityTest) }, modifier = Modifier.heightIn(min = Spacing.minTouch)) { Text("Check capacity") }
        }
    }
    if (ui.probe == null && ui.selected == null && !ui.busy && ui.devices.isNotEmpty()) {
        Text("Select a drive to see its details. If a drive is unplugged, it disappears from this list and any earlier result is cleared.", color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
}

@Composable
internal fun DeviceRow(d: DeviceEntry, selected: Boolean, onClick: () -> Unit) {
    Card(
        onClick = onClick, enabled = d.supported, modifier = Modifier.fillMaxWidth(),
        colors = CardDefaults.cardColors(containerColor = if (selected) MaterialTheme.colorScheme.primaryContainer else MaterialTheme.colorScheme.surface),
    ) {
        Column(Modifier.padding(14.dp)) {
            Text(d.label, fontWeight = FontWeight.Medium)
            val status = when {
                !d.supported -> "Unsupported: ${d.reason}"
                d.permitted -> "Access granted"
                else -> "Tap to grant USB access"
            }.let { if (selected) "Selected · $it" else it }
            Text(status, color = if (d.supported) MaterialTheme.colorScheme.onSurfaceVariant else Semantic.colors.warning, fontSize = 13.sp)
        }
    }
}

@Composable
internal fun AnalysisScreen(vm: MainViewModel) {
    val ui by vm.ui.collectAsStateWithLifecycle()
    val a = ui.analysis
    if (a == null) { Text("Select an image first.", color = MaterialTheme.colorScheme.onSurfaceVariant); return }
    Panel("Can BootForge write this?") {
        Text(writeVerdict(a), color = compatibilityColor(a.compatibility), fontWeight = FontWeight.Medium)
        Text(compatibilityLabel(a.compatibility), color = compatibilityColor(a.compatibility), fontSize = 14.sp)
        if (a.compatibilityExplanation.isNotBlank()) Text(a.compatibilityExplanation, color = MaterialTheme.colorScheme.onSurfaceVariant, fontSize = 14.sp)
        a.reasons.forEach { Text("• $it", color = MaterialTheme.colorScheme.onSurfaceVariant, fontSize = 13.sp) }
        missingStrategyLines(a).forEach { Text("• $it", color = Semantic.colors.warning, fontSize = 13.sp) }
    }
    Panel("Detected from the image structure") {
        Kv("Container", a.container); Kv("Partition table", a.hybrid); Kv("OS family", a.os)
        if (a.arch.isNotEmpty()) Kv("Architecture", a.arch.joinToString())
        a.volumeId?.let { Kv("Volume label", it) }
        Kv("BIOS boot entry", a.biosBoot?.toString() ?: "n/a"); Kv("UEFI boot entry", a.efiBoot?.toString() ?: "n/a")
        Kv("Size", humanBytes(a.sizeBytes)); Kv("Raw write viable", a.rawWriteViable.toString())
    }
    a.classification?.let { c ->
        Panel("What the engine found") {
            Text(classificationSummary(c), color = MaterialTheme.colorScheme.onSurfaceVariant, fontSize = 14.sp)
            if (c.environments.isNotEmpty()) Text("Boot environments: ${environmentsLine(c)}", color = MaterialTheme.colorScheme.onSurfaceVariant, fontSize = 14.sp)
            c.evidence.forEach { Text("• $it", color = MaterialTheme.colorScheme.onSurfaceVariant, fontSize = 13.sp) }
            c.limitations.forEach { Text("• $it", color = Semantic.colors.warning, fontSize = 13.sp) }
        }
    }
    Panel("Firmware and verification") {
        firmwareLines(a).forEach { (k, v) -> Text("$k: $v", color = MaterialTheme.colorScheme.onSurfaceVariant, fontSize = 13.sp) }
        Text(VERIFICATION_NOTE, color = MaterialTheme.colorScheme.onSurfaceVariant, fontSize = 13.sp)
    }
    a.warnings.forEach { Warning(it) }
    Nav(vm, Screen.Config)
}

@Composable
internal fun ConfigScreen(vm: MainViewModel) {
    val ui by vm.ui.collectAsStateWithLifecycle()
    val a = ui.analysis ?: return
    Panel("Recommended creation method") {
        Kv("Profile", a.profile ?: "none"); Kv("Method", a.method ?: "none")
        a.reasons.forEach { Text("• $it", color = MaterialTheme.colorScheme.onSurfaceVariant, fontSize = 14.sp) }
        if (a.executable && a.method == "RawWrite") Text("Raw (DD) write preserves the image's own partition table and boot structures.", color = Semantic.colors.success, fontSize = 14.sp)
        else if (a.executable) Text("Files are extracted to a new GPT + FAT32 EFI System Partition. UEFI only; boot is not tested by BootForge.", color = Semantic.colors.warning, fontSize = 14.sp)
        else Warning("This version cannot create media from this image. Nothing will be written.", MaterialTheme.colorScheme.error)
    }
    a.profileDetail?.let { p ->
        Panel("What this method provides") {
            Kv("Legacy BIOS", p.biosBoot); Kv("UEFI", p.uefiBoot); Kv("Secure Boot", p.secureBoot)
            Kv("Extra tools", p.externalTools); Kv("Verification", p.verification)
            Text("Limits: ${p.knownLimitations}", color = MaterialTheme.colorScheme.onSurfaceVariant, fontSize = 13.sp)
        }
    }
    Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
        OutlinedButton(onClick = { vm.go(Screen.Advanced) }) { Text("Advanced") }
        Button(onClick = { vm.go(Screen.Confirm) }, enabled = a.executable && (a.compatibility == "SUPPORTED" || a.compatibility == "SUPPORTED_WITH_LIMITATIONS") && ui.probe?.eligible == true) { Text("Continue") }
    }
}

@Composable
internal fun AdvancedScreen(vm: MainViewModel) {
    val ui by vm.ui.collectAsStateWithLifecycle()
    Panel("Verification") {
        Row(
            verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.SpaceBetween,
            modifier = Modifier.fillMaxWidth().heightIn(min = Spacing.minTouch)
                .toggleable(value = ui.verify, role = Role.Switch, onValueChange = vm::setVerify),
        ) {
            Text("Read back and compare after writing", modifier = Modifier.weight(1f)); Switch(checked = ui.verify, onCheckedChange = null)
        }
    }
    Panel("Transfer buffer: ${ui.bufferMiB} MiB") {
        Slider(value = ui.bufferMiB.toFloat(), onValueChange = { vm.setBufferMiB(it.toInt()) }, valueRange = 1f..4f, steps = 2)
        Text("Larger buffers reduce overhead; the best value depends on the drive. Measure before changing.", color = MaterialTheme.colorScheme.onSurfaceVariant, fontSize = 13.sp)
    }
    Panel("Largest SCSI transfer: ${ui.maxTransferKiB} KiB") {
        listOf(64, 128, 256, 512, 1024).forEach { kib ->
            OutlinedButton(onClick = { vm.setMaxTransferKiB(kib) }, enabled = ui.maxTransferKiB != kib) { Text("$kib KiB") }
        }
    }
    OutlinedButton(onClick = { vm.go(Screen.Config) }) { Text("Back") }
}

@Composable
internal fun ConfirmScreen(vm: MainViewModel) {
    val ui by vm.ui.collectAsStateWithLifecycle()
    val p = ui.probe; val a = ui.analysis
    if (p == null || a == null) { Text("Select an image and a drive first.", color = MaterialTheme.colorScheme.onSurfaceVariant); return }
    Panel("This drive will be erased") {
        Kv("Manufacturer", p.vendor.ifBlank { "unknown" }); Kv("Model", p.model.ifBlank { "unknown" })
        Kv("Capacity", humanBytes(p.capacityBytes)); Kv("Connection", p.connection.uppercase())
        Kv("Image", ui.imageName ?: "image"); Kv("Image size", humanBytes(a.sizeBytes)); Kv("Method", methodDescription(a.method))
    }
    BatteryPanel(vm, a.sizeBytes)
    Warning("ALL EXISTING DATA ON THIS DRIVE WILL BE PERMANENTLY DESTROYED.", MaterialTheme.colorScheme.error)
    Text("To confirm, type exactly:", color = MaterialTheme.colorScheme.onSurfaceVariant)
    Text(p.confirmationPhrase, fontFamily = FontFamily.Monospace, color = MaterialTheme.colorScheme.onSurface)
    OutlinedTextField(value = ui.typedPhrase, onValueChange = vm::setTyped, singleLine = true, label = { Text("Confirmation phrase") }, modifier = Modifier.fillMaxWidth())
    Text("The confirmation is bound to this exact drive. If it is unplugged or replaced, it becomes invalid.", color = MaterialTheme.colorScheme.onSurfaceVariant, fontSize = 13.sp)
    Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
        OutlinedButton(onClick = { vm.go(Screen.Config) }) { Text("Back") }
        Button(
            onClick = vm::startWrite, enabled = vm.canStart(),
            colors = ButtonDefaults.buttonColors(containerColor = MaterialTheme.colorScheme.error, contentColor = MaterialTheme.colorScheme.onError),
            modifier = Modifier.heightIn(min = Spacing.minTouch),
        ) { Text("Erase and write") }
    }
}

private fun methodDescription(m: String?) = when (m) {
    "RawWrite" -> "Raw write (exact copy of the image)"
    "IsoExtract" -> "Extract files to a new GPT + FAT32 partition (UEFI only)"
    else -> m ?: "-"
}

private fun phaseLabel(p: Int) = when (p) { 1 -> "Writing"; 2 -> "Flushing to the drive"; 3 -> "Verifying (reading back)"; 4 -> "Finishing"; else -> "Preparing" }

@Composable
internal fun ProgressScreen(vm: MainViewModel) {
    val op by OperationRepository.state.collectAsStateWithLifecycle()
    val ui by vm.ui.collectAsStateWithLifecycle()
    // Tick once a second so elapsed time and rate keep moving between progress callbacks.
    val now by produceState(System.currentTimeMillis()) { while (true) { value = System.currentTimeMillis(); delay(1000) } }
    val stats = transferStats(now, op.startedAtMs, op.phaseStartedAtMs, op.phaseStartBytes, op.doneBytes, op.totalBytes)
    val connected = ui.activeDeviceName?.let { n -> ui.devices.any { it.deviceName == n } } ?: false
    val isCapacity = op.kind == OpKind.CAPACITY_TEST
    val label = if (isCapacity) capacityPhaseLabel(op.phase) else phaseLabel(op.phase)
    Panel(label) {
        if (op.phase == 3) Text(if (isCapacity) "Reading the test data back and comparing it block by block. This does not change the drive." else "Reading everything back from the drive and comparing it with the source. This does not change the drive.", color = MaterialTheme.colorScheme.onSurfaceVariant)
        val f = if (op.totalBytes > 0) (op.doneBytes.toFloat() / op.totalBytes).coerceIn(0f, 1f) else 0f
        LinearProgressIndicator(progress = { f }, modifier = Modifier.fillMaxWidth())
        Text("${humanBytes(op.doneBytes)} of ${humanBytes(op.totalBytes)}  (${percentText(op.doneBytes, op.totalBytes)})", color = MaterialTheme.colorScheme.onSurfaceVariant)
        Kv("Current operation", label)
        Kv("Elapsed", formatDuration(stats.elapsedMs / 1000))
        Kv("Measured rate", formatRate(stats.bytesPerSecond))
        Kv("Time remaining", stats.etaSeconds?.let { formatDuration(it) } ?: "not enough data yet")
        Kv("Drive connection", if (connected) "connected" else "NOT DETECTED", if (connected) Semantic.colors.success else MaterialTheme.colorScheme.error)
        Kv("Drive", op.devicePath); if (!isCapacity) Kv("Image", op.imageName)
    }
    if (!connected) Warning(if (isCapacity) "The drive is no longer detected. The test cannot finish and the drive holds test data." else "The drive is no longer detected. The write cannot succeed and the drive may be partially overwritten.", MaterialTheme.colorScheme.error)
    Warning("Keep the drive connected. Do not close BootForge from recents.")
    // Informational only: a falling battery never cancels or interrupts the write.
    batteryDuringWriteNotice(ui.battery)?.let { Warning(it, if (levelFor(ui.battery.percent) == BatteryLevel.CRITICAL) MaterialTheme.colorScheme.error else Semantic.colors.warning) }
    OutlinedButton(onClick = vm::cancel) { Text("Cancel") }
}

@Composable
internal fun ReportScreen(vm: MainViewModel) {
    val op by OperationRepository.state.collectAsStateWithLifecycle()
    if (op.kind == OpKind.CAPACITY_TEST) {
        CapacityReport(vm)
        return
    }
    val kind = completionOf(op)
    val x = explain(op)
    val color = when (kind) {
        Completion.WRITTEN_AND_VERIFIED -> Semantic.colors.success
        Completion.WRITTEN_VERIFICATION_UNAVAILABLE -> Semantic.colors.warning
        else -> MaterialTheme.colorScheme.error
    }
    Panel(kind?.title ?: "No operation") {
        if (kind != null) Text(op.message, color = color)
        Kv("Drive", op.devicePath); Kv("Image", op.imageName)
        op.outcome?.let { o ->
            Kv("Bytes written", humanBytes(o.imageBytes))
            Kv("Average rate", String.format(Locale.US, "%.1f MiB/s", o.mibPerSecond))
            Kv("Write", "completed")
            Kv(
                "Verification",
                when (kind) {
                    Completion.WRITTEN_AND_VERIFIED -> "VERIFIED (read back from the drive and compared)"
                    Completion.WRITTEN_VERIFICATION_UNAVAILABLE -> "NOT PERFORMED"
                    else -> "FAILED"
                },
                if (kind?.isGood == true) Semantic.colors.success else Semantic.colors.warning,
            )
            if (o.isExtraction) {
                Kv("Method", "Files extracted to a new GPT + FAT32 (EFI System Partition)")
                Kv("Source file system", o.sourceFilesystem ?: "-")
                Kv("Files / folders", "${o.files} / ${o.directories}")
                Kv("Files re-read and verified", if (o.verificationPerformed) "${o.filesVerified}" else "none (verification off)")
                Warning("UEFI only: no legacy BIOS boot code is written.", Semantic.colors.warning)
            } else {
                o.sha256?.let { Text("SHA-256 of the source image (not a proof of the drive's content):", color = MaterialTheme.colorScheme.onSurfaceVariant); Text(it, fontFamily = FontFamily.Monospace, fontSize = 12.sp) }
            }
            Warning("Boot has not been tested. Only booting the drive proves it boots.")
        }
        op.error?.let { Kv("Failure class", it.cls) }
    }
    x?.let {
        Panel("What happened") {
            Kv("What failed", it.whatFailed)
            Kv("What is known", it.whatIsKnown)
            Kv("State of the drive", it.driveState, if (it.driveState.contains("must not") || it.driveState.contains("not trustworthy")) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurface)
            Kv("What to do next", it.nextStep)
        }
    }
    Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
        OutlinedButton(onClick = { vm.go(Screen.Diagnostics) }) { Text("Diagnostics") }
        Button(onClick = vm::finishOperation) { Text("Done") }
    }
}

@Composable
internal fun CapacityTestScreen(vm: MainViewModel) {
    val ui by vm.ui.collectAsStateWithLifecycle()
    Text(
        "Some USB drives are sold with a larger size than they really have. They accept files up to their real size, then lose or corrupt everything past it without any error.",
        color = MaterialTheme.colorScheme.onSurfaceVariant,
    )
    Panel("What this test can tell you") {
        Text("It writes test data across the drive, reads it back and finds where the drive stops storing data correctly.")
        Text("It cannot prove that the brand on the case is genuine. A drive that stores its full size can still be a copy, and a failing genuine drive can fail the test.", color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
    OutlinedButton(onClick = vm::refreshDevices, modifier = Modifier.heightIn(min = Spacing.minTouch)) { Text("Rescan") }
    if (ui.devices.isEmpty()) Text("No USB devices detected. Connect the drive through a USB OTG adapter.", color = MaterialTheme.colorScheme.onSurfaceVariant)
    ui.devices.forEach { d -> DeviceRow(d, d.deviceName == ui.selected?.deviceName) { vm.selectDevice(d) } }
    if (ui.busy) LinearProgressIndicator(Modifier.fillMaxWidth())
    ui.probeError?.let { Warning(it, MaterialTheme.colorScheme.error) }
    val p = ui.probe
    if (p != null) {
        Panel("Drive") {
            Kv("Manufacturer", p.vendor.ifBlank { "not reported" })
            Kv("Model", p.model.ifBlank { "not reported" })
            Kv("Serial", if (p.serial != null) "reported" else "not reported")
            Kv("Reported capacity", humanBytes(p.capacityBytes))
        }
        if (p.indicators.isNotEmpty()) {
            Panel("Warning signs (not proof)") {
                p.indicators.forEach { Warning(it) }
                Text("These hints are weak. Only the test below measures the real capacity.", color = MaterialTheme.colorScheme.onSurfaceVariant, fontSize = 13.sp)
            }
        }
        Panel("Test type") {
            ModeRow("Quick test", "Samples about 256 MiB spread over the drive. Finds most fakes but can miss some. A clean result is not a proof.", ui.capacityMode == CAPACITY_QUICK) { vm.setCapacityMode(CAPACITY_QUICK) }
            ModeRow("Full test", "Writes and reads every block. Conclusive, and it shows the real size. Much slower.", ui.capacityMode == CAPACITY_FULL) { vm.setCapacityMode(CAPACITY_FULL) }
            Text(capacityEstimateText(ui.capacityMode, p.capacityBytes), color = MaterialTheme.colorScheme.onSurfaceVariant, fontSize = 13.sp)
        }
        val blocked = vm.capacityBlocker()
        if (blocked != null) Warning(blocked, MaterialTheme.colorScheme.error)
        BatteryPanel(vm, p.capacityBytes)
        Warning("ALL EXISTING DATA ON THIS DRIVE WILL BE PERMANENTLY DESTROYED. The drive will have no partition table afterwards.", MaterialTheme.colorScheme.error)
        Text("To confirm, type exactly:", color = MaterialTheme.colorScheme.onSurfaceVariant)
        Text(p.confirmationPhrase, fontFamily = FontFamily.Monospace, color = MaterialTheme.colorScheme.onSurface)
        OutlinedTextField(value = ui.typedPhrase, onValueChange = vm::setTyped, singleLine = true, label = { Text("Confirmation phrase") }, modifier = Modifier.fillMaxWidth())
        Button(
            onClick = vm::startCapacityTest, enabled = vm.canStartCapacity(),
            colors = ButtonDefaults.buttonColors(containerColor = MaterialTheme.colorScheme.error, contentColor = MaterialTheme.colorScheme.onError),
            modifier = Modifier.fillMaxWidth().heightIn(min = Spacing.minTouch),
        ) { Text("Erase and test") }
    }
    OutlinedButton(onClick = { vm.go(Screen.Dashboard) }, modifier = Modifier.heightIn(min = Spacing.minTouch)) { Text("Dashboard") }
}

@Composable
private fun ModeRow(title: String, detail: String, selected: Boolean, onClick: () -> Unit) {
    Row(
        Modifier.fillMaxWidth().heightIn(min = Spacing.minTouch).selectable(selected = selected, onClick = onClick, role = Role.RadioButton),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        RadioButton(selected = selected, onClick = null)
        Column(Modifier.padding(start = Spacing.md)) {
            Text(title, color = MaterialTheme.colorScheme.onSurface)
            Text(detail, color = MaterialTheme.colorScheme.onSurfaceVariant, fontSize = 13.sp)
        }
    }
}

@Composable
private fun CapacityReport(vm: MainViewModel) {
    val op by OperationRepository.state.collectAsStateWithLifecycle()
    val o = op.capacity
    val verdict = o?.let { capacityVerdictOf(it) }
    val color = when (verdict) {
        CapacityVerdict.VERIFIED_FULL -> Semantic.colors.success
        CapacityVerdict.NO_PROBLEM_IN_SAMPLE -> Semantic.colors.warning
        else -> MaterialTheme.colorScheme.error
    }
    val title = when {
        verdict != null -> verdict.title
        op.status == OpStatus.CANCELLED -> "Test cancelled"
        op.status == OpStatus.INTERRUPTED -> "Test interrupted"
        op.status == OpStatus.SUCCEEDED -> "Test finished"
        else -> "Test failed"
    }
    Panel(title) {
        Text(if (o != null) capacityExplanation(o) else op.message, color = color)
        Kv("Drive", op.devicePath)
        if (o != null) {
            Kv("Test", if (o.mode == CAPACITY_FULL) "Full (every block)" else "Quick (sampled)")
            Kv("Reported capacity", formatSize(o.reportedBytes))
            o.realBytes?.let { Kv("Real capacity", "about ${formatSize(it)}", color) }
            if (o.realBytes == null && o.realBytesMin != null && o.realBytesMax != null) {
                Kv("Real capacity", "${formatSize(o.realBytesMin)} to ${formatSize(o.realBytesMax)}", color)
            }
            Kv("Data tested", formatSize(o.bytesTested))
            Kv("Write speed", String.format(Locale.US, "%.1f MiB/s", o.writeMiBPerSecond))
            Kv("Read speed", String.format(Locale.US, "%.1f MiB/s", o.readMiBPerSecond))
        }
    }
    if (o != null && o.indicators.isNotEmpty()) {
        Panel("Warning signs (not proof)") { o.indicators.forEach { Warning(it) } }
    }
    if (verdict == CapacityVerdict.NO_PROBLEM_IN_SAMPLE) Warning("Only parts of the drive were tested. Run the full test for a conclusive answer.")
    op.error?.let { e ->
        Panel("What happened") {
            Kv("Failure class", e.cls)
            e.recovery?.let { Kv("What to do next", it) }
        }
    }
    Panel("State of the drive") {
        Text(if (o != null || op.status == OpStatus.SUCCEEDED) capacityDriveState(o) else "The test did not finish, so it says nothing about the drive's real size. The drive may hold test data and has no usable partition table. Format it on a computer, or write an image with BootForge.")
    }
    Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
        OutlinedButton(onClick = { vm.go(Screen.Diagnostics) }, modifier = Modifier.heightIn(min = Spacing.minTouch)) { Text("Diagnostics") }
        Button(onClick = vm::finishOperation, modifier = Modifier.heightIn(min = Spacing.minTouch)) { Text("Done") }
    }
}

@Composable
internal fun DiagnosticsScreen(vm: MainViewModel) {
    val ui by vm.ui.collectAsStateWithLifecycle()
    val op by OperationRepository.state.collectAsStateWithLifecycle()
    val context = LocalContext.current
    val version = runCatching { NativeBridge.nativeVersion() }.getOrNull()
    val appVersion = runCatching { context.packageManager.getPackageInfo(context.packageName, 0) }.getOrNull()
    val report = buildDiagnosticReport(
        ReportInput(
            appVersion = appVersion?.versionName ?: "?",
            appBuild = appVersion?.let { PackageInfoCompat.getLongVersionCode(it).toString() } ?: "?",
            androidSdk = android.os.Build.VERSION.SDK_INT,
            engineVersion = version,
            state = op, probe = ui.probe, analysis = ui.analysis,
            extraLog = listOfNotNull(NativeBridge.loadError?.let { "engine load error: $it" }),
        ),
    )
    Panel("Engine") { Kv("Native engine", version ?: "not loaded: ${NativeBridge.loadError}"); Kv("Operation state", op.status.name) }
    Panel("Report (what would be shared)") {
        Text("Contains no drive serial number, image name or file contents. Review it before sharing.", color = MaterialTheme.colorScheme.onSurfaceVariant, fontSize = 13.sp)
        Text(report, fontFamily = FontFamily.Monospace, fontSize = 11.sp, color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
    Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
        OutlinedButton(onClick = { vm.go(Screen.Dashboard) }) { Text("Back") }
        Button(onClick = {
            val send = Intent(Intent.ACTION_SEND).setType("text/plain")
                .putExtra(Intent.EXTRA_SUBJECT, "BootForge diagnostic report")
                .putExtra(Intent.EXTRA_TEXT, report)
            context.startActivity(Intent.createChooser(send, "Share diagnostic report"))
        }) { Text("Share report") }
    }
}
