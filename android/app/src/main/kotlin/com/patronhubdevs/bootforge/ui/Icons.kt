package com.patronhubdevs.bootforge.ui

import androidx.compose.material3.Icon
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.graphics.vector.PathParser
import androidx.compose.ui.unit.dp
import com.patronhubdevs.bootforge.NavIcon

/**
 * Simple outline icons in the Lucide style: 24 x 24 grid, 2 px round strokes, no fills. Drawn here as vector
 * paths so the app needs no icon library. The shapes are original line drawings, not copied artwork.
 */
private fun outline(name: String, vararg paths: String): ImageVector =
    ImageVector.Builder(name = name, defaultWidth = 24.dp, defaultHeight = 24.dp, viewportWidth = 24f, viewportHeight = 24f).apply {
        for (d in paths) {
            addPath(
                pathData = PathParser().parsePathString(d).toNodes(),
                stroke = SolidColor(Color.Black), strokeLineWidth = 2f,
                strokeLineCap = StrokeCap.Round, strokeLineJoin = StrokeJoin.Round,
            )
        }
    }.build()

private val dashboard by lazy { outline("dashboard", "M3 3h7v7H3z", "M14 3h7v7h-7z", "M14 14h7v7h-7z", "M3 14h7v7H3z") }
private val usb by lazy {
    outline("usb", "M12 3v13", "M9 6l3-3 3 3", "M9.5 19a2.5 2.5 0 1 0 5 0a2.5 2.5 0 1 0 -5 0", "M12 12l4-2.5V7", "M14.5 4h3v3h-3z", "M12 14l-4-2v-2")
}
private val disc by lazy { outline("disc", "M2 12a10 10 0 1 0 20 0a10 10 0 1 0 -20 0", "M10 12a2 2 0 1 0 4 0a2 2 0 1 0 -4 0") }
private val write by lazy { outline("write", "M12 3v12", "M7 10l5 5 5-5", "M4 21h16") }
private val verify by lazy { outline("verify", "M12 22s8-4 8-10V5l-8-3-8 3v7c0 6 8 10 8 10z", "M9 12l2 2 4-4") }
private val tools by lazy { outline("tools", "M4 8h8", "M16 8h4", "M4 16h4", "M12 16h8", "M14 5v6", "M10 13v6") }
private val inspect by lazy { outline("inspect", "M3 10.5a7.5 7.5 0 1 0 15 0a7.5 7.5 0 1 0 -15 0", "M21 21l-5.2-5.2") }
private val speed by lazy { outline("speed", "M4 18a9 9 0 1 1 16 0", "M12 14l4-5") }
private val settings by lazy {
    outline(
        "settings", "M9 12a3 3 0 1 0 6 0a3 3 0 1 0 -6 0", "M12 2v3", "M12 19v3", "M2 12h3", "M19 12h3",
        "M4.9 4.9l2.1 2.1", "M17 17l2.1 2.1", "M4.9 19.1L7 17", "M17 7l2.1-2.1",
    )
}
private val info by lazy { outline("info", "M2 12a10 10 0 1 0 20 0a10 10 0 1 0 -20 0", "M12 16v-4", "M12 8h.01") }
private val menu by lazy { outline("menu", "M4 6h16", "M4 12h16", "M4 18h16") }

internal fun vectorFor(icon: NavIcon): ImageVector = when (icon) {
    NavIcon.DASHBOARD -> dashboard
    NavIcon.USB -> usb
    NavIcon.DISC -> disc
    NavIcon.WRITE -> write
    NavIcon.VERIFY -> verify
    NavIcon.TOOLS -> tools
    NavIcon.INSPECT -> inspect
    NavIcon.SPEED -> speed
    NavIcon.SETTINGS -> settings
    NavIcon.INFO -> info
    NavIcon.MENU -> menu
}

/** Decorative by default: the text next to an icon carries the meaning. */
@Composable
internal fun AppIcon(icon: NavIcon, tint: Color, modifier: Modifier = Modifier, description: String? = null) {
    Icon(imageVector = vectorFor(icon), contentDescription = description, tint = tint, modifier = modifier)
}
