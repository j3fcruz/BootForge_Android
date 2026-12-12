package com.patronhubdevs.bootforge.ui

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.DrawerValue
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalDrawerSheet
import androidx.compose.material3.ModalNavigationDrawer
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.rememberDrawerState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.patronhubdevs.bootforge.BuildConfig
import com.patronhubdevs.bootforge.MainViewModel
import com.patronhubdevs.bootforge.NavDestination
import com.patronhubdevs.bootforge.NavIcon
import com.patronhubdevs.bootforge.NavLayout
import com.patronhubdevs.bootforge.OperationRepository
import com.patronhubdevs.bootforge.Screen
import com.patronhubdevs.bootforge.SIDEBAR_WIDTH_DP
import com.patronhubdevs.bootforge.WriteReadiness
import com.patronhubdevs.bootforge.backTarget
import com.patronhubdevs.bootforge.dashboardColumns
import com.patronhubdevs.bootforge.destinationFor
import com.patronhubdevs.bootforge.effectiveScreen
import com.patronhubdevs.bootforge.navLayoutFor
import com.patronhubdevs.bootforge.navSections
import com.patronhubdevs.bootforge.navigationLocked
import com.patronhubdevs.bootforge.screenTitle
import com.patronhubdevs.bootforge.targetScreen
import kotlinx.coroutines.launch

@Composable
private fun NavItem(d: NavDestination, active: Boolean, enabled: Boolean, onClick: () -> Unit) {
    val scheme = MaterialTheme.colorScheme
    val textColor = when {
        !enabled -> scheme.onSurfaceVariant.copy(alpha = 0.6f)
        active -> scheme.onPrimaryContainer
        else -> scheme.onSurface
    }
    Row(
        Modifier.fillMaxWidth().heightIn(min = Spacing.minTouch).clip(RoundedCornerShape(10.dp))
            .background(if (active) scheme.primaryContainer else Color.Transparent)
            .selectable(selected = active, enabled = enabled, role = Role.Tab, onClick = onClick)
            .padding(end = Spacing.md),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        // The active marker is a bar as well as a fill, so the state does not depend on colour alone.
        Box(Modifier.padding(vertical = Spacing.sm).width(3.dp).height(24.dp).clip(RoundedCornerShape(2.dp)).background(if (active) scheme.primary else Color.Transparent))
        AppIcon(d.icon, textColor, Modifier.padding(start = Spacing.md).height(22.dp).width(22.dp))
        Text(d.label, color = textColor, fontWeight = if (active) FontWeight.SemiBold else FontWeight.Normal, modifier = Modifier.padding(start = Spacing.md))
    }
}

/** The navigation list shared by the permanent sidebar and the phone drawer. */
@Composable
private fun NavigationContent(current: NavDestination, locked: Boolean, onNavigate: (NavDestination) -> Unit, modifier: Modifier = Modifier) {
    Column(modifier.verticalScroll(rememberScrollState()).padding(horizontal = Spacing.md, vertical = Spacing.lg), verticalArrangement = Arrangement.spacedBy(Spacing.xs)) {
        Text("BootForge", color = MaterialTheme.colorScheme.onSurface, style = MaterialTheme.typography.titleLarge, modifier = Modifier.padding(horizontal = Spacing.md).semantics { heading() })
        Text("PatronHubDevs", color = MaterialTheme.colorScheme.onSurfaceVariant, style = MaterialTheme.typography.labelMedium, modifier = Modifier.padding(horizontal = Spacing.md))
        Spacer(Modifier.height(Spacing.md))
        navSections().forEach { (section, items) ->
            Text(
                section.title, color = MaterialTheme.colorScheme.onSurfaceVariant, style = MaterialTheme.typography.labelSmall,
                modifier = Modifier.padding(start = Spacing.md, top = Spacing.md, bottom = Spacing.xs),
            )
            items.forEach { d -> NavItem(d, active = d == current, enabled = !locked, onClick = { onNavigate(d) }) }
        }
        if (locked) {
            Text(
                "An operation is running. Navigation returns when it ends.", color = MaterialTheme.colorScheme.onSurfaceVariant,
                style = MaterialTheme.typography.bodySmall, modifier = Modifier.padding(Spacing.md),
            )
        }
        Spacer(Modifier.height(Spacing.md))
        Text("v${BuildConfig.VERSION_NAME}", color = MaterialTheme.colorScheme.onSurfaceVariant, style = MaterialTheme.typography.labelSmall, modifier = Modifier.padding(horizontal = Spacing.md))
    }
}

@Composable
fun BootForgeApp(vm: MainViewModel) {
    val ui by vm.ui.collectAsStateWithLifecycle()
    val op by OperationRepository.state.collectAsStateWithLifecycle()
    val screen = effectiveScreen(ui.screen, op.status, op.startedAtMs, ui.reportPostponedFor)
    val locked = navigationLocked(op.status)
    val widthDp = LocalConfiguration.current.screenWidthDp
    val layout = navLayoutFor(widthDp)
    val write = WriteReadiness(ui.imageUri != null, ui.analysis?.executable, ui.probe?.eligible)
    val current = destinationFor(screen)
    val drawerState = rememberDrawerState(DrawerValue.Closed)
    val scope = rememberCoroutineScope()

    BackHandler(enabled = drawerState.isOpen) { scope.launch { drawerState.close() } }
    BackHandler(enabled = !drawerState.isOpen && screen != Screen.Dashboard && screen != Screen.Progress && screen != Screen.Report) {
        vm.go(backTarget(screen))
    }

    val onNavigate: (NavDestination) -> Unit = { d ->
        vm.navigate(targetScreen(d, write))
        scope.launch { drawerState.close() }
    }
    val title = screenTitle(screen, op)

    Surface(Modifier.fillMaxSize(), color = MaterialTheme.colorScheme.background) {
        // Low-battery warning or block; shown over whichever screen asked to start a write.
        BatteryDialog(vm)
        if (layout == NavLayout.SIDEBAR) {
            Row(Modifier.fillMaxSize()) {
                Box(Modifier.width(SIDEBAR_WIDTH_DP.dp).fillMaxHeight().background(MaterialTheme.colorScheme.surface)) {
                    NavigationContent(current, locked, onNavigate, Modifier.safeDrawingPadding())
                }
                Box(Modifier.width(1.dp).fillMaxHeight().background(MaterialTheme.colorScheme.outline))
                Column(
                    Modifier.weight(1f).fillMaxHeight()
                        .windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.End + WindowInsetsSides.Vertical))
                        .padding(horizontal = Spacing.xl, vertical = Spacing.lg),
                ) {
                    Text(title, style = MaterialTheme.typography.headlineSmall, modifier = Modifier.semantics { heading() })
                    Spacer(Modifier.height(Spacing.md))
                    Column(Modifier.weight(1f).verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(Spacing.md)) {
                        ScreenBody(vm, screen, dashboardColumns(widthDp))
                    }
                }
            }
        } else {
            ModalNavigationDrawer(
                drawerState = drawerState, gesturesEnabled = !locked,
                drawerContent = {
                    ModalDrawerSheet(drawerContainerColor = MaterialTheme.colorScheme.surface) {
                        NavigationContent(current, locked, onNavigate)
                    }
                },
            ) {
                Column(Modifier.fillMaxSize().safeDrawingPadding().padding(horizontal = Spacing.lg)) {
                    Row(Modifier.fillMaxWidth().padding(vertical = Spacing.xs), verticalAlignment = Alignment.CenterVertically) {
                        IconButton(onClick = { scope.launch { drawerState.open() } }, enabled = !locked, modifier = Modifier.heightIn(min = Spacing.minTouch)) {
                            AppIcon(NavIcon.MENU, MaterialTheme.colorScheme.onSurface, description = "Open navigation menu")
                        }
                        Text(title, style = MaterialTheme.typography.titleLarge, modifier = Modifier.padding(start = Spacing.xs).semantics { heading() })
                    }
                    Spacer(Modifier.height(Spacing.xs))
                    Column(Modifier.weight(1f).verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(Spacing.md)) {
                        ScreenBody(vm, screen, 1)
                    }
                }
            }
        }
    }
}

@Composable
private fun ScreenBody(vm: MainViewModel, screen: Screen, dashboardColumns: Int) {
    when (screen) {
        Screen.Dashboard -> DashboardScreen(vm, dashboardColumns)
        Screen.Image -> ImageScreen(vm)
        Screen.Device -> DeviceScreen(vm)
        Screen.Analysis -> AnalysisScreen(vm)
        Screen.Config -> ConfigScreen(vm)
        Screen.Advanced -> AdvancedScreen(vm)
        Screen.Confirm -> ConfirmScreen(vm)
        Screen.Progress -> ProgressScreen(vm)
        Screen.Report -> ReportScreen(vm)
        Screen.Diagnostics -> DiagnosticsScreen(vm)
        Screen.About -> AboutScreen(vm)
        Screen.Settings -> SettingsScreen(vm)
        Screen.Help -> HelpScreen(vm)
        Screen.CapacityTest -> CapacityTestScreen(vm)
        Screen.Tools -> ToolsScreen(vm)
        Screen.IsoInspector -> IsoInspectorScreen(vm)
        Screen.Checksum -> ChecksumScreen(vm)
        Screen.SpeedTest -> SpeedTestScreen(vm)
        Screen.Partitions -> PartitionInspectorScreen(vm)
        Screen.BootMedia -> BootMediaScreen(vm)
        Screen.Licenses -> LicensesScreen(vm)
    }
}
