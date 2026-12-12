package com.patronhubdevs.bootforge

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class OpenSourceLicensesTest {
    @Test fun copyrightHolderAndYearAreAsRequired() {
        assertEquals("Copyright (c) 2026 PatronHubDevs IT Services", OpenSourceLicenses.COPYRIGHT_LINE)
        assertEquals("MIT", OpenSourceLicenses.SPDX_ID)
    }

    @Test fun mitTextIsTheStandardTextWithTheCopyrightLine() {
        val t = OpenSourceLicenses.MIT_TEXT
        assertTrue(t.startsWith("MIT License\n\nCopyright (c) 2026 PatronHubDevs IT Services\n\nPermission is hereby granted, free of charge"))
        for (phrase in listOf(
            "The above copyright notice and this permission notice shall be included in all",
            "THE SOFTWARE IS PROVIDED \"AS IS\", WITHOUT WARRANTY OF ANY KIND",
            "OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE",
        )) assertTrue(phrase, t.contains(phrase))
    }

    @Test fun scopeStatementDoesNotClaimTheWholeApplicationIsMit() {
        val s = OpenSourceLicenses.SCOPE_STATEMENT.lowercase()
        assertTrue(s.contains("own source code"))
        assertTrue(s.contains("third-party"))
        assertTrue(s.contains("not declared mit-licensed"))
        assertFalse(s.contains("entire application is mit"))
    }

    @Test fun aboutCopyrightLineNoLongerSaysAllRightsReserved() {
        val line = copyrightLine(2026)
        assertFalse(line.contains("All rights reserved"))
        assertTrue(line.contains("MIT"))
        assertTrue(line.contains(Publisher.NAME))
    }
}
