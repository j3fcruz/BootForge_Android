package com.patronhubdevs.bootforge.ui

import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.sp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.patronhubdevs.bootforge.ANDROID_LIMITATION_LINES
import com.patronhubdevs.bootforge.BOOT_NOT_VERIFIED_NOTE
import com.patronhubdevs.bootforge.ChecksumAlgo
import com.patronhubdevs.bootforge.ChecksumVerdict
import com.patronhubdevs.bootforge.FindingLevel
import com.patronhubdevs.bootforge.MainViewModel
import com.patronhubdevs.bootforge.MediaInspection
import com.patronhubdevs.bootforge.OperationRepository
import com.patronhubdevs.bootforge.SPEED_TEST_SIZES_MIB
import com.patronhubdevs.bootforge.Screen
import com.patronhubdevs.bootforge.SpeedOutcome
import com.patronhubdevs.bootforge.ToolRun
import com.patronhubdevs.bootforge.bootMediaDataLine
import com.patronhubdevs.bootforge.bootMediaFindings
import com.patronhubdevs.bootforge.bootMediaHeadline
import com.patronhubdevs.bootforge.classificationSummary
import com.patronhubdevs.bootforge.compareChecksum
import com.patronhubdevs.bootforge.environmentsLine
import com.patronhubdevs.bootforge.formatSize
import com.patronhubdevs.bootforge.mbPerSecond
import com.patronhubdevs.bootforge.percentText
import com.patronhubdevs.bootforge.readSpeedText
import com.patronhubdevs.bootforge.speedOutcomeText
import com.patronhubdevs.bootforge.speedTestSpaceNeeded
import com.patronhubdevs.bootforge.tableDescription
import com.patronhubdevs.bootforge.usbIdText
import com.patronhubdevs.bootforge.writeVerdict
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.ui.draw.clip
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.foundation.clickable

// ---------------------------------------------------------------------------------------------
// Tools hub and the five tool screens. The USB Checker is the existing drive screen (Screen.Device).
// ---------------------------------------------------------------------------------------------

@Composable
private fun ToolCard(glyph: String, title: String, description: String, onClick: () -> Unit) {
    Card(
        onClick = onClick, modifier = Modifier.fillMaxWidth().heightIn(min = Spacing.minTouch),
        colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surface),
        border = BorderStroke(1.dp, MaterialTheme.colorScheme.outline),
    ) {
        Row(Modifier.padding(Spacing.lg), verticalAlignment = Alignment.CenterVertically) {
            // A text monogram instead of an icon font: no extra dependency, always legible.
            Surface(shape = CircleShape, color = MaterialTheme.colorScheme.primaryContainer, modifier = Modifier.size(40.dp)) {
                Box(Modifier.size(40.dp), contentAlignment = Alignment.Center) {
                    Text(glyph, color = MaterialTheme.colorScheme.onPrimaryContainer, fontWeight = FontWeight.Bold)
                }
            }
            Column(Modifier.padding(start = Spacing.lg)) {
                Text(title, color = MaterialTheme.colorScheme.onSurface, fontWeight = FontWeight.Medium)
                Text(description, color = MaterialTheme.colorScheme.onSurfaceVariant, fontSize = 13.sp)
            }
        }
    }
}

@Composable
internal fun ToolsScreen(vm: MainViewModel) {
    Text("Practical tools for creating and troubleshooting bootable USB media. Every tool except the drive capacity check leaves the drive's contents unchanged.", color = MaterialTheme.colorScheme.onSurfaceVariant)
    ToolCard("U", "USB Checker", "Detected drives, vendor and product IDs, reported capacity, connection status.") { vm.go(Screen.Device) }
    ToolCard("I", "ISO Inspector", "What an ISO or disk image contains: file system, boot entries, Windows or Linux indicators. Read-only.") { vm.go(Screen.IsoInspector) }
    ToolCard("#", "ISO Checksum Verifier", "SHA-256, SHA-1 and MD5 of a file, compared with the value on the download page. Read-only.") { vm.go(Screen.Checksum) }
    ToolCard("S", "USB Speed Test", "Read speed from the drive and write speed through a temporary file. Never touches your files.") { vm.go(Screen.SpeedTest) }
    ToolCard("P", "USB Partition Inspector", "Partition table (MBR or GPT), file systems, sizes, EFI System Partition. Read-only.") { vm.go(Screen.Partitions) }
    ToolCard("C", "USB Capacity Check", "Finds drives that report more capacity than they have. Erases the drive; asks you to type a confirmation.") { vm.go(Screen.CapacityTest) }
    ToolCard("B", "Boot Media Verifier", "Compare a drive with its source image and check its boot files. Read-only; it cannot test booting.") { vm.go(Screen.BootMedia) }
    OutlinedButton(onClick = { vm.go(Screen.Dashboard) }, modifier = Modifier.heightIn(min = Spacing.minTouch)) { Text("Dashboard") }
}

@Composable
private fun RunProgress(run: ToolRun<*>, label: String, onCancel: () -> Unit) {
    if (!run.running) return
    Panel(label) {
        if (run.total > 0) {
            LinearProgressIndicator(progress = { (run.done.toFloat() / run.total).coerceIn(0f, 1f) }, modifier = Modifier.fillMaxWidth())
            Text("${formatSize(run.done)} of ${formatSize(run.total)}  (${percentText(run.done, run.total)})", color = MaterialTheme.colorScheme.onSurfaceVariant)
        } else {
            LinearProgressIndicator(Modifier.fillMaxWidth())
        }
        OutlinedButton(onClick = onCancel, modifier = Modifier.heightIn(min = Spacing.minTouch)) { Text("Cancel") }
    }
}

@Composable
private fun ToolBack(vm: MainViewModel) {
    OutlinedButton(onClick = { vm.go(Screen.Tools) }, modifier = Modifier.heightIn(min = Spacing.minTouch)) { Text("Tools") }
}

/** The drive picker shared by the drive tools: the same list and permission flow as the USB Checker. */
@Composable
private fun DrivePicker(vm: MainViewModel) {
    val ui by vm.ui.collectAsStateWithLifecycle()
    Row(horizontalArrangement = Arrangement.spacedBy(Spacing.md), verticalAlignment = Alignment.CenterVertically) {
        OutlinedButton(onClick = vm::refreshDevices, modifier = Modifier.heightIn(min = Spacing.minTouch)) { Text("Rescan") }
        Text("Connect the drive through a USB OTG adapter.", color = MaterialTheme.colorScheme.onSurfaceVariant, fontSize = 13.sp)
    }
    if (ui.devices.isEmpty()) Text("No USB devices detected.", color = MaterialTheme.colorScheme.onSurfaceVariant)
    ui.devices.forEach { d -> DeviceRow(d, d.deviceName == ui.selected?.deviceName) { vm.selectDevice(d) } }
    if (ui.busy) LinearProgressIndicator(Modifier.fillMaxWidth())
    ui.probeError?.let { Warning(it, MaterialTheme.colorScheme.error) }
}

@Composable
private fun ErrorLine(text: String?) {
    if (text != null) Warning(text, MaterialTheme.colorScheme.error)
}

// ------------------------------------------------------------------------------- ISO Inspector

@Composable
internal fun IsoInspectorScreen(vm: MainViewModel) {
    val ui by vm.ui.collectAsStateWithLifecycle()
    val launcher = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri -> if (uri != null) vm.pickImage(uri) }
    Text("Choose an ISO or disk image to see what it contains. The file is only read; nothing is written anywhere.", color = MaterialTheme.colorScheme.onSurfaceVariant)
    Button(onClick = { launcher.launch(arrayOf("*/*")) }, modifier = Modifier.fillMaxWidth().heightIn(min = Spacing.minTouch)) { Text("Choose ISO / IMG") }
    if (ui.busy) { Text("Inspecting image…", color = MaterialTheme.colorScheme.onSurfaceVariant); LinearProgressIndicator(Modifier.fillMaxWidth()) }
    ErrorLine(ui.analysisError)
    val a = ui.analysis
    if (a != null && !ui.busy) {
        Panel("File") {
            Kv("Name", ui.imageName ?: "image")
            Kv("Size", "${humanBytes(a.sizeBytes)} (${a.sizeBytes} bytes)")
            Kv("File system / container", a.container)
            a.volumeId?.let { Kv("Volume label", it) }
            Kv("Partition table inside the image", a.hybrid)
        }
        Panel("Boot indicators") {
            Kv("BIOS boot entry (El Torito)", a.biosBoot?.let { if (it) "present" else "absent" } ?: "not applicable")
            Kv("UEFI boot entry (El Torito)", a.efiBoot?.let { if (it) "present" else "absent" } ?: "not applicable")
            Kv("EFI loaders found", if (a.arch.isEmpty()) "none" else a.arch.joinToString())
            Text("These are entries and files found in the image. They show what the image offers; they do not show that a computer will boot it.", color = MaterialTheme.colorScheme.onSurfaceVariant, fontSize = 13.sp)
        }
        a.classification?.let { c ->
            Panel("Detected media") {
                Kv("Operating system family", a.os)
                Text(classificationSummary(c), color = MaterialTheme.colorScheme.onSurface)
                if (c.environments.isNotEmpty()) Text("Boot environments: ${environmentsLine(c)}", color = MaterialTheme.colorScheme.onSurfaceVariant, fontSize = 14.sp)
                c.evidence.forEach { Text("• $it", color = MaterialTheme.colorScheme.onSurfaceVariant, fontSize = 13.sp) }
            }
            if (c.limitations.isNotEmpty() || c.mediaClass == "UNKNOWN" || c.mediaClass == "UNSUPPORTED") {
                Panel("Unsupported or unidentified structure") {
                    if (c.mediaClass == "UNKNOWN") Text("BootForge could not identify this image from its structure. That does not mean it is broken; it means no rule matched.", color = Semantic.colors.warning, fontSize = 14.sp)
                    c.limitations.forEach { Text("• $it", color = Semantic.colors.warning, fontSize = 13.sp) }
                }
            }
        }
        if (a.wimFiles.isNotEmpty()) {
            Panel("Windows image files (WIM)") {
                a.wimFiles.forEach { w ->
                    Kv(w.path, "${humanBytes(w.size)}${w.images?.let { n -> ", $n image(s)" } ?: ""}${w.compression?.let { c -> ", $c" } ?: ""}${if (w.valid) "" else " (invalid)"}")
                }
            }
        }
        Panel("Can BootForge write this?") {
            Text(writeVerdict(a), color = if (a.executable) Semantic.colors.success else Semantic.colors.warning)
            a.reasons.forEach { Text("• $it", color = MaterialTheme.colorScheme.onSurfaceVariant, fontSize = 13.sp) }
        }
        a.warnings.forEach { Warning(it) }
    }
    ToolBack(vm)
}

// ------------------------------------------------------------------------------- Checksum

@Composable
internal fun ChecksumScreen(vm: MainViewModel) {
    val ui by vm.ui.collectAsStateWithLifecycle()
    val launcher = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri -> if (uri != null) vm.startChecksum(uri) }
    Text("Calculates SHA-256, SHA-1 and MD5 of a file and compares them with the checksum published on the download page. The file is read in pieces, so even a multi-gigabyte ISO is fine, and nothing is written.", color = MaterialTheme.colorScheme.onSurfaceVariant)
    Button(onClick = { launcher.launch(arrayOf("*/*")) }, enabled = !ui.toolBusy, modifier = Modifier.fillMaxWidth().heightIn(min = Spacing.minTouch)) { Text("Choose file") }
    ui.checksumFileName?.let { Kv("File", it) }
    RunProgress(ui.checksumRun, "Calculating", vm::cancelTool)
    ErrorLine(ui.checksumRun.error)
    val r = ui.checksumRun.result
    if (r != null) {
        Panel("Checksums") {
            Kv("Size", "${humanBytes(r.bytes)} (${r.bytes} bytes)")
            ChecksumAlgo.values().forEach { algo ->
                Text(algo.label + if (algo.legacy) " (legacy)" else "", color = MaterialTheme.colorScheme.onSurfaceVariant, fontSize = 13.sp)
                Text(r.hex[algo] ?: "-", fontFamily = FontFamily.Monospace, fontSize = 12.sp, color = MaterialTheme.colorScheme.onSurface)
            }
        }
        Panel("Compare with the published value") {
            OutlinedTextField(
                value = ui.checksumExpected, onValueChange = vm::setChecksumExpected, label = { Text("Expected checksum") },
                modifier = Modifier.fillMaxWidth(),
            )
            val c = compareChecksum(ui.checksumExpected, r.hex)
            when (c.verdict) {
                ChecksumVerdict.MATCH -> { Text("MATCH", color = Semantic.colors.success, fontWeight = FontWeight.Bold); Text(c.message, color = MaterialTheme.colorScheme.onSurfaceVariant, fontSize = 14.sp) }
                ChecksumVerdict.MISMATCH -> { Text("MISMATCH", color = MaterialTheme.colorScheme.error, fontWeight = FontWeight.Bold); Text(c.message, color = MaterialTheme.colorScheme.onSurfaceVariant, fontSize = 14.sp) }
                ChecksumVerdict.INVALID_INPUT -> Warning(c.message)
                ChecksumVerdict.NOT_ENTERED -> Text(c.message, color = MaterialTheme.colorScheme.onSurfaceVariant, fontSize = 14.sp)
            }
        }
        Text("A matching checksum shows the file is the one the publisher listed, byte for byte. It does not show that the ISO is safe or that it will boot.", color = MaterialTheme.colorScheme.onSurfaceVariant, fontSize = 13.sp)
    }
    ToolBack(vm)
}

// ------------------------------------------------------------------------------- Speed test

@Composable
internal fun SpeedTestScreen(vm: MainViewModel) {
    val ui by vm.ui.collectAsStateWithLifecycle()
    val folderLauncher = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocumentTree()) { uri -> if (uri != null) vm.pickSpeedFolder(uri) }
    Panel("Read speed (drive is not changed)") {
        Text("Reads the first 256 MiB of the drive directly over USB. This needs no free space and changes nothing. While BootForge reads, Android's file manager cannot open the drive.", color = MaterialTheme.colorScheme.onSurfaceVariant, fontSize = 14.sp)
        DrivePicker(vm)
        val blocked = vm.driveToolBlocker()
        if (blocked != null && ui.selected != null) Warning(blocked)
        Button(onClick = vm::startReadSpeed, enabled = blocked == null, modifier = Modifier.fillMaxWidth().heightIn(min = Spacing.minTouch)) { Text("Test read speed") }
        RunProgress(ui.readSpeedRun, "Reading", vm::cancelTool)
        ErrorLine(ui.readSpeedRun.error)
        ui.readSpeedRun.result?.let { r ->
            Text(mbPerSecond(r.mibPerSecond), color = Semantic.colors.success, fontWeight = FontWeight.Bold)
            Text(readSpeedText(r), color = MaterialTheme.colorScheme.onSurfaceVariant, fontSize = 14.sp)
        }
    }
    Panel("Write speed (writes a temporary file)") {
        Warning("This test WRITES test data. It needs free space on the drive (the test size plus a margin) and it creates one temporary file, which it deletes afterwards. It never opens or changes your existing files and never touches the partition table.")
        Text("Android must have mounted the drive for this test, so use it with the drive connected normally. Choose a folder on the drive:", color = MaterialTheme.colorScheme.onSurfaceVariant, fontSize = 14.sp)
        OutlinedButton(onClick = { folderLauncher.launch(null) }, enabled = !ui.toolBusy, modifier = Modifier.heightIn(min = Spacing.minTouch)) { Text("Choose folder on the drive") }
        ui.speedFolderName?.let { Kv("Folder", it) }
        SPEED_TEST_SIZES_MIB.forEach { mib ->
            Row(
                Modifier.fillMaxWidth().heightIn(min = Spacing.minTouch).selectable(selected = ui.speedSizeMiB == mib, onClick = { vm.setSpeedSize(mib) }, role = Role.RadioButton),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                RadioButton(selected = ui.speedSizeMiB == mib, onClick = null)
                Column(Modifier.padding(start = Spacing.md)) {
                    Text(formatSize(mib.toLong() shl 20), color = MaterialTheme.colorScheme.onSurface)
                    Text("needs about ${formatSize(speedTestSpaceNeeded(mib.toLong() shl 20))} free", color = MaterialTheme.colorScheme.onSurfaceVariant, fontSize = 12.sp)
                }
            }
        }
        val blockedW = if (ui.speedFolderUri == null) "Choose a folder first." else if (ui.toolBusy || OperationRepository.isRunning) "Another operation is running." else null
        blockedW?.let { Text(it, color = MaterialTheme.colorScheme.onSurfaceVariant, fontSize = 13.sp) }
        Button(onClick = vm::startWriteSpeed, enabled = blockedW == null, modifier = Modifier.fillMaxWidth().heightIn(min = Spacing.minTouch)) { Text("Test write speed") }
        RunProgress(ui.writeSpeedRun, "Writing test file", vm::cancelTool)
        ErrorLine(ui.writeSpeedRun.error)
        ui.writeSpeedRun.result?.let { o ->
            val ok = o is SpeedOutcome.Done
            if (o is SpeedOutcome.Done) Text(mbPerSecond(o.mibPerSecond), color = Semantic.colors.success, fontWeight = FontWeight.Bold)
            Text(speedOutcomeText(o), color = if (ok) MaterialTheme.colorScheme.onSurfaceVariant else Semantic.colors.warning, fontSize = 14.sp)
            if (o is SpeedOutcome.Done) Text("Slowest second: ${mbPerSecond(o.slowestMibPerSecond)}. This figure includes the file system, so it is lower than the drive's raw speed.", color = MaterialTheme.colorScheme.onSurfaceVariant, fontSize = 13.sp)
        }
    }
    ToolBack(vm)
}

// ------------------------------------------------------------------------------- Partition inspector

@Composable
private fun MediaPanels(m: MediaInspection) {
    Panel("Drive") {
        Kv("Capacity", humanBytes(m.capacityBytes)); Kv("Block size", "${m.blockSize} B")
        Kv("USB ID (vendor:product)", usbIdText(m.vendorId, m.productId))
        Kv("Partition table", tableDescription(m.table))
        m.gptValid?.let { Kv("GPT checksums", if (it) "valid" else "FAILED", if (it) Semantic.colors.success else MaterialTheme.colorScheme.error) }
        m.gptBackupPresent?.let { Kv("Backup GPT at end of drive", if (it) "present" else "missing") }
        m.diskSignature?.let { Kv("MBR disk signature", it) }
        m.wholeDriveFilesystem?.let { Kv("Whole-drive file system", it) }
    }
    if (m.partitions.isEmpty()) {
        Text("No partitions listed.", color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
    m.partitions.forEach { p ->
        Panel("Partition ${p.index}${if (p.isEsp) " · EFI System Partition" else ""}") {
            Kv("Type", p.type)
            Kv("Size", humanBytes(p.sizeBytes))
            Kv("Start block", p.startLba.toString())
            Kv("File system", p.filesystem ?: "not recognised")
            p.label?.let { Kv("Volume label", it) }
            p.name?.let { Kv("Name", it) }
            if (p.bootableFlag) Kv("Boot / active flag", "set")
        }
    }
    if (m.bootFiles.isNotEmpty()) {
        Panel("Boot files found") {
            m.bootFiles.forEach { f -> Kv(f.path, "${f.role}, ${humanBytes(f.size)}") }
            if (m.uefiArchitectures.isNotEmpty()) Text("UEFI fallback loader for: ${m.uefiArchitectures.joinToString()}", color = Semantic.colors.success, fontSize = 14.sp)
        }
    }
    Panel("Notes") {
        m.notes.forEach { Text("• $it", color = MaterialTheme.colorScheme.onSurfaceVariant, fontSize = 13.sp) }
    }
}

@Composable
internal fun PartitionInspectorScreen(vm: MainViewModel) {
    val ui by vm.ui.collectAsStateWithLifecycle()
    Text("Reads the partition table and each partition's file system directly from the drive. Read-only: it cannot change the drive.", color = MaterialTheme.colorScheme.onSurfaceVariant)
    DrivePicker(vm)
    val blocked = vm.driveToolBlocker()
    if (blocked != null && ui.selected != null) Warning(blocked)
    Button(onClick = vm::inspectPartitions, enabled = blocked == null, modifier = Modifier.fillMaxWidth().heightIn(min = Spacing.minTouch)) { Text("Inspect partitions") }
    RunProgress(ui.partitionRun, "Reading", vm::cancelTool)
    ErrorLine(ui.partitionRun.error)
    ui.partitionRun.result?.let { MediaPanels(it) }
    Panel("What Android allows") { ANDROID_LIMITATION_LINES.forEach { Text("• $it", color = MaterialTheme.colorScheme.onSurfaceVariant, fontSize = 13.sp) } }
    ToolBack(vm)
}

// ------------------------------------------------------------------------------- Boot media verifier

@Composable
internal fun BootMediaScreen(vm: MainViewModel) {
    val ui by vm.ui.collectAsStateWithLifecycle()
    val launcher = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri -> if (uri != null) vm.pickImage(uri) }
    Text("After writing, check the drive against the image it was made from. This reads the drive and the image; it changes nothing.", color = MaterialTheme.colorScheme.onSurfaceVariant)
    Panel("1 · Source image") {
        Text(ui.imageName ?: "No image selected")
        ui.analysis?.let { Text(if (it.executable) "BootForge can check against this image (${if (it.method == "RawWrite") "raw copy" else "extracted files"})." else "BootForge does not write this image, so it cannot check a drive against it.", color = if (it.executable) Semantic.colors.success else Semantic.colors.warning, fontSize = 14.sp) }
        ErrorLine(ui.analysisError)
        OutlinedButton(onClick = { launcher.launch(arrayOf("*/*")) }, modifier = Modifier.heightIn(min = Spacing.minTouch)) { Text("Choose ISO / IMG") }
    }
    Panel("2 · Drive") { DrivePicker(vm) }
    val blocked = vm.driveToolBlocker() ?: if (ui.analysis?.executable != true) "Choose an image that BootForge can write." else null
    if (blocked != null) Text(blocked, color = MaterialTheme.colorScheme.onSurfaceVariant, fontSize = 13.sp)
    Button(onClick = vm::startBootCheck, enabled = blocked == null, modifier = Modifier.fillMaxWidth().heightIn(min = Spacing.minTouch)) { Text("Verify drive against image") }
    RunProgress(ui.bootCheckRun, "Reading and comparing", vm::cancelTool)
    ErrorLine(ui.bootCheckRun.error)
    ui.bootCheckRun.result?.let { c ->
        Panel("Data check") {
            Text(bootMediaHeadline(c), color = if (c.dataVerified) Semantic.colors.success else MaterialTheme.colorScheme.error, fontWeight = FontWeight.Bold)
            Text(bootMediaDataLine(c), color = MaterialTheme.colorScheme.onSurfaceVariant, fontSize = 14.sp)
            c.checks.forEach { Text("• $it", color = MaterialTheme.colorScheme.onSurfaceVariant, fontSize = 13.sp) }
        }
        Panel("Structure") {
            bootMediaFindings(c).forEach {
                val col = when (it.level) { FindingLevel.OK -> Semantic.colors.success; FindingLevel.WARNING -> Semantic.colors.warning; FindingLevel.INFO -> MaterialTheme.colorScheme.onSurfaceVariant; FindingLevel.ERROR -> MaterialTheme.colorScheme.error }
                Text("• ${it.text}", color = col, fontSize = 14.sp)
            }
        }
        Panel("Boot") {
            Kv("Boot verified", "NO", Semantic.colors.warning)
            Text(BOOT_NOT_VERIFIED_NOTE, color = MaterialTheme.colorScheme.onSurfaceVariant, fontSize = 14.sp)
        }
        MediaPanels(c.media)
    }
    ToolBack(vm)
}
