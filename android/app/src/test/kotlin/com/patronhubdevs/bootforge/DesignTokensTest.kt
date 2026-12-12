package com.patronhubdevs.bootforge

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class DesignTokensTest {
    private val schemes = listOf("dark" to DesignTokens.dark, "light" to DesignTokens.light)

    @Test fun contrastMatchesKnownReferenceValues() {
        assertEquals(21.0, contrastRatio(0xFFFFFFFF, 0xFF000000), 0.001)
        assertEquals(1.0, contrastRatio(0xFF123456, 0xFF123456), 0.001)
    }

    @Test fun everyTextColourIsReadableOnTheBackgroundAndSurface() {
        for ((name, s) in schemes) {
            val text = mapOf(
                "onSurface" to s.onSurface, "onSurfaceVariant" to s.onSurfaceVariant, "primary" to s.primary,
                "error" to s.error, "success" to s.success, "warning" to s.warning, "info" to s.info,
            )
            for ((label, colour) in text) for (bg in listOf(s.background, s.surface)) {
                val ratio = contrastRatio(colour, bg)
                assertTrue("$name: $label on ${bg.toString(16)} is only $ratio", ratio >= 4.5)
            }
        }
    }

    @Test fun buttonLabelsAreReadableOnTheirFill() {
        for ((name, s) in schemes) {
            assertTrue("$name onPrimary", contrastRatio(s.onPrimary, s.primary) >= 4.5)
            assertTrue("$name onError", contrastRatio(s.onError, s.error) >= 4.5)
            assertTrue("$name onPrimaryContainer", contrastRatio(s.onPrimaryContainer, s.primaryContainer) >= 4.5)
        }
    }
}
