package com.patronhubdevs.bootforge

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File

class AboutTest {
    private fun model(
        versionName: String? = "0.3.0", versionCode: Long? = 3, engine: String? = "0.3.0", product: String? = null, year: Int = 2026,
        buildType: String = "debug",
    ) = buildAboutModel(
        appName = "BootForge", versionName = versionName, versionCode = versionCode, buildType = buildType,
        applicationId = "com.patronhubdevs.bootforge", androidRelease = "14", apiLevel = 34,
        engineVersion = engine, year = year, productWebsite = product,
    )

    // ---- publisher identity ----------------------------------------------------------------

    @Test fun publisherIdentityIsTheOfficialOne() {
        val m = model()
        assertEquals("PatronHubDevs IT Services", m.publisher)
        assertEquals("https://patronhubdevs.com", m.publisherWebsite)
        assertEquals("Official Website", Publisher.WEBSITE_LABEL)
        assertEquals("https://patronhubdevs.com", safeHttpsUrl(m.publisherWebsite))
    }

    @Test fun copyrightUsesTheGivenYearAndThePublisherName() {
        assertEquals("© 2031 PatronHubDevs IT Services. BootForge source code: MIT License. Third-party components keep their own licences.", model(year = 2031).copyright)
    }

    // ---- product website: never invented ----------------------------------------------------------

    @Test fun noProductWebsiteIsShownUnlessOneIsAssigned() {
        assertNull("no URL has been assigned to BootForge, so none may be shown", PRODUCT_WEBSITE_URL)
        assertNull(model().productWebsite)
        assertNull(model(product = "").productWebsite)
    }

    @Test fun assignedProductWebsiteMustBeHttps() {
        assertEquals("https://example.patronhubdevs.com", model(product = "https://example.patronhubdevs.com").productWebsite)
        assertNull(model(product = "http://example.patronhubdevs.com").productWebsite)
        assertNull(model(product = "javascript:alert(1)").productWebsite)
        assertNull(model(product = "intent://x#Intent;end").productWebsite)
        assertNull(model(product = "https://user:pw@example.com").productWebsite)
        assertNull(model(product = "https://").productWebsite)
        assertNull(model(product = "not a url").productWebsite)
    }

    // ---- values come through unchanged; missing values are marked, not invented ----------------------

    @Test fun runtimeValuesArePassedThrough() {
        val m = model(buildType = "release")
        assertEquals("BootForge", m.appName); assertEquals("0.3.0", m.versionName); assertEquals("3", m.buildNumber)
        assertEquals("Release", m.buildType); assertEquals("com.patronhubdevs.bootforge", m.applicationId)
        assertEquals("14", m.androidRelease); assertEquals(34, m.apiLevel)
        assertEquals("Debug", model(buildType = "debug").buildType)
    }

    @Test fun unavailableValuesSayUnavailable() {
        val m = model(versionName = null, versionCode = null)
        assertEquals("unavailable", m.versionName); assertEquals("unavailable", m.buildNumber)
        assertNull("no version means no release notes", m.whatsNew)
    }

    @Test fun engineRowIsOmittedWhenTheEngineIsNotLoaded() {
        assertNull(model(engine = null).engineVersion)
        assertNull(model(engine = "  ").engineVersion)
        assertEquals("0.3.0", model(engine = "0.3.0").engineVersion)
    }

    // ---- changelog / version mapping ----------------------------------------------------------------

    @Test fun whatsNewIsExactlyTheInstalledVersionsNotes() {
        assertEquals("0.3.0", model(versionName = "0.3.0").whatsNew!!.versionName)
        assertEquals("0.2.0", model(versionName = "0.2.0").whatsNew!!.versionName)
    }

    @Test fun anUnknownVersionNeverBorrowsAnotherReleasesNotes() {
        assertNull(model(versionName = "9.9.9").whatsNew)
        assertNull(model(versionName = "0.3").whatsNew)
        assertNull(model(versionName = "0.3.0-debug").whatsNew)
    }

    @Test fun changelogEntriesAreUniqueAndNonEmpty() {
        val names = Changelog.releases.map { it.versionName }
        assertEquals(names.size, names.toSet().size)
        Changelog.releases.forEach { assertTrue(it.versionName, it.sections().isNotEmpty()) }
        // only sections with items are produced, in the documented order
        val s = Changelog.forVersion("0.2.0")!!.sections().map { it.first }
        assertEquals(listOf("New features", "Improvements", "Security"), s)
    }

    @Test fun theBuildFilesVersionHasReleaseNotes() {
        // Keeps the changelog and the version in build.gradle.kts from drifting apart.
        val candidates = listOf("build.gradle.kts", "app/build.gradle.kts", "android/app/build.gradle.kts")
        val gradle = candidates.map(::File).firstOrNull { it.isFile && it.readText().contains("versionName") }
        assertNotNull("build.gradle.kts not found from ${File(".").absolutePath}", gradle)
        val v = Regex("""versionName\s*=\s*"([^"]+)"""").find(gradle!!.readText())!!.groupValues[1]
        assertNotNull("no release notes for versionName $v in Changelog.kt", Changelog.forVersion(v))
    }

    @Test fun noChangelogTextClaimsBootTestingOrUas() {
        val all = Changelog.releases.flatMap { r -> r.sections().flatMap { it.second } }.joinToString("\n").lowercase()
        assertFalse(all.contains("uas support"))
        assertFalse(all.contains("boots on"))
    }
}
