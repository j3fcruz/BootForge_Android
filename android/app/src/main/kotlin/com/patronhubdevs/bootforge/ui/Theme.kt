package com.patronhubdevs.bootforge.ui

import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.ColorScheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Typography
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.patronhubdevs.bootforge.DesignTokens

/** Spacing scale in 4 dp steps. Screens use these instead of literal numbers. */
object Spacing {
    val xs = 4.dp
    val sm = 8.dp
    val md = 12.dp
    val lg = 16.dp
    val xl = 20.dp
    /** Smallest touch target for a primary action. */
    val minTouch = 48.dp
}

/** Status colours that Material's scheme has no slot for. Each has at least 4.5:1 contrast on the surface. */
@Immutable
class SemanticColors(val success: Color, val warning: Color, val info: Color)

private val LocalSemanticColors = staticCompositionLocalOf { SemanticColors(Color.Unspecified, Color.Unspecified, Color.Unspecified) }

object Semantic {
    val colors: SemanticColors
        @Composable get() = LocalSemanticColors.current
}

private fun DesignTokens.Scheme.semantic() = SemanticColors(Color(success), Color(warning), Color(info))

private val darkScheme: ColorScheme = DesignTokens.dark.let {
    darkColorScheme(
        primary = Color(it.primary), onPrimary = Color(it.onPrimary),
        primaryContainer = Color(it.primaryContainer), onPrimaryContainer = Color(it.onPrimaryContainer),
        background = Color(it.background), onBackground = Color(it.onSurface),
        surface = Color(it.surface), onSurface = Color(it.onSurface),
        surfaceVariant = Color(it.surfaceVariant), onSurfaceVariant = Color(it.onSurfaceVariant),
        error = Color(it.error), onError = Color(it.onError), outline = Color(it.outline),
    )
}

private val lightScheme: ColorScheme = DesignTokens.light.let {
    lightColorScheme(
        primary = Color(it.primary), onPrimary = Color(it.onPrimary),
        primaryContainer = Color(it.primaryContainer), onPrimaryContainer = Color(it.onPrimaryContainer),
        background = Color(it.background), onBackground = Color(it.onSurface),
        surface = Color(it.surface), onSurface = Color(it.onSurface),
        surfaceVariant = Color(it.surfaceVariant), onSurfaceVariant = Color(it.onSurfaceVariant),
        error = Color(it.error), onError = Color(it.onError), outline = Color(it.outline),
    )
}

/** One hierarchy, in sp so it follows the system font size. */
private val typography = Typography(
    headlineSmall = TextStyle(fontSize = 24.sp, lineHeight = 32.sp, fontWeight = FontWeight.SemiBold),
    titleMedium = TextStyle(fontSize = 16.sp, lineHeight = 24.sp, fontWeight = FontWeight.Medium),
    titleSmall = TextStyle(fontSize = 14.sp, lineHeight = 20.sp, fontWeight = FontWeight.Medium),
    bodyLarge = TextStyle(fontSize = 16.sp, lineHeight = 24.sp),
    bodyMedium = TextStyle(fontSize = 14.sp, lineHeight = 20.sp),
    bodySmall = TextStyle(fontSize = 12.sp, lineHeight = 16.sp),
    labelLarge = TextStyle(fontSize = 14.sp, lineHeight = 20.sp, fontWeight = FontWeight.Medium),
    labelMedium = TextStyle(fontSize = 12.sp, lineHeight = 16.sp, fontWeight = FontWeight.Medium),
    labelSmall = TextStyle(fontSize = 11.sp, lineHeight = 16.sp, fontWeight = FontWeight.Medium),
)

/** Follows the system light/dark setting. */
@Composable
fun BootForgeTheme(content: @Composable () -> Unit) {
    val dark = isSystemInDarkTheme()
    val tokens = if (dark) DesignTokens.dark else DesignTokens.light
    CompositionLocalProvider(LocalSemanticColors provides tokens.semantic()) {
        MaterialTheme(colorScheme = if (dark) darkScheme else lightScheme, typography = typography, content = content)
    }
}
