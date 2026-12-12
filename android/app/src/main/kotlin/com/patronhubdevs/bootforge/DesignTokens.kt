package com.patronhubdevs.bootforge

import kotlin.math.pow

/**
 * Colour values of the design system as plain ARGB numbers, so the contrast of every text/background pair can be
 * unit tested on the JVM. `ui/Theme.kt` turns these into Compose colours; nothing else defines colours.
 */
object DesignTokens {
    data class Scheme(
        val background: Long, val surface: Long, val surfaceVariant: Long, val outline: Long,
        val onSurface: Long, val onSurfaceVariant: Long,
        val primary: Long, val onPrimary: Long, val primaryContainer: Long, val onPrimaryContainer: Long,
        val error: Long, val onError: Long,
        val success: Long, val warning: Long, val info: Long,
    )

    val dark = Scheme(
        background = 0xFF0B1426, surface = 0xFF12203A, surfaceVariant = 0xFF1A2B4A, outline = 0xFF2E4468,
        onSurface = 0xFFE6EDF7, onSurfaceVariant = 0xFF9FB0C8,
        primary = 0xFF6FA3FF, onPrimary = 0xFF0B1426, primaryContainer = 0xFF1E4FA8, onPrimaryContainer = 0xFFFFFFFF,
        error = 0xFFFF7B7B, onError = 0xFF0B1426,
        success = 0xFF4CC38A, warning = 0xFFF2B84B, info = 0xFF6CB6FF,
    )

    val light = Scheme(
        background = 0xFFF4F6FB, surface = 0xFFFFFFFF, surfaceVariant = 0xFFE3E9F4, outline = 0xFFB9C4D8,
        onSurface = 0xFF0F1B33, onSurfaceVariant = 0xFF4A5B78,
        primary = 0xFF1E4FA8, onPrimary = 0xFFFFFFFF, primaryContainer = 0xFFD6E3FF, onPrimaryContainer = 0xFF0B1B3F,
        error = 0xFFB3261E, onError = 0xFFFFFFFF,
        success = 0xFF1B7F4F, warning = 0xFF8A5A00, info = 0xFF0B5CAD,
    )
}

/** WCAG 2.x relative luminance of an opaque 0xAARRGGBB colour. */
fun relativeLuminance(argb: Long): Double {
    fun channel(shift: Int): Double {
        val c = ((argb shr shift) and 0xFF) / 255.0
        return if (c <= 0.03928) c / 12.92 else ((c + 0.055) / 1.055).pow(2.4)
    }
    return 0.2126 * channel(16) + 0.7152 * channel(8) + 0.0722 * channel(0)
}

/** WCAG contrast ratio (1.0 to 21.0) between two opaque colours. */
fun contrastRatio(foreground: Long, background: Long): Double {
    val a = relativeLuminance(foreground)
    val b = relativeLuminance(background)
    return (maxOf(a, b) + 0.05) / (minOf(a, b) + 0.05)
}
