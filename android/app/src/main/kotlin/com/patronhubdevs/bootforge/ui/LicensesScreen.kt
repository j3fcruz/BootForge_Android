package com.patronhubdevs.bootforge.ui

import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.unit.sp
import com.patronhubdevs.bootforge.MainViewModel
import com.patronhubdevs.bootforge.OpenSourceLicenses
import com.patronhubdevs.bootforge.R
import com.patronhubdevs.bootforge.Screen

/** About > Open Source Licenses: BootForge's own licence, what it covers, and every bundled third-party notice. */
@Composable
internal fun LicensesScreen(vm: MainViewModel) {
    val context = LocalContext.current
    var showFull by remember { mutableStateOf(false) }
    // The notices file is bundled in the app (res/raw) and generated from the dependency lock file.
    val notices = remember(context) {
        runCatching { context.resources.openRawResource(R.raw.third_party_notices).bufferedReader().use { it.readText() } }
            .getOrElse { "The bundled notices could not be read: ${it.message}" }
    }
    Panel("BootForge") {
        Kv("Licence", "MIT (SPDX: ${OpenSourceLicenses.SPDX_ID})")
        Kv("Copyright holder", OpenSourceLicenses.HOLDER)
        Text(OpenSourceLicenses.SCOPE_STATEMENT, color = MaterialTheme.colorScheme.onSurfaceVariant, fontSize = 13.sp)
        Text(OpenSourceLicenses.MIT_TEXT, fontFamily = FontFamily.Monospace, fontSize = 11.sp, color = MaterialTheme.colorScheme.onSurface)
    }
    Panel("Third-party components") {
        Text(
            "These libraries are not covered by BootForge's licence. Each keeps its own licence and copyright notice, reproduced in full below.",
            color = MaterialTheme.colorScheme.onSurfaceVariant, fontSize = 13.sp,
        )
        OutlinedButton(onClick = { showFull = !showFull }, modifier = Modifier.fillMaxWidth().heightIn(min = Spacing.minTouch)) {
            Text(if (showFull) "Hide notices and licence texts" else "Show notices and licence texts")
        }
        if (showFull) Text(notices, fontFamily = FontFamily.Monospace, fontSize = 11.sp, color = MaterialTheme.colorScheme.onSurface)
    }
    OutlinedButton(onClick = { vm.go(Screen.About) }, modifier = Modifier.heightIn(min = Spacing.minTouch)) { Text("Back") }
}
