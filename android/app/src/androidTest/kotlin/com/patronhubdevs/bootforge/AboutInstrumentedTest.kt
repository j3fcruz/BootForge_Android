package com.patronhubdevs.bootforge

import android.content.pm.PackageManager
import androidx.core.content.pm.PackageInfoCompat
import androidx.test.core.app.ApplicationProvider
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** Runs on a device/emulator. NOT executed by the author's build environment. */
class AboutInstrumentedTest {
    private val ctx = ApplicationProvider.getApplicationContext<android.content.Context>()

    @Test fun installedPackageMatchesTheIdentityAboutShows() {
        assertEquals("com.patronhubdevs.bootforge", ctx.packageName)
        val info = ctx.packageManager.getPackageInfo(ctx.packageName, 0)
        assertEquals(BuildConfig.VERSION_NAME, info.versionName)
        assertEquals(BuildConfig.VERSION_CODE.toLong(), PackageInfoCompat.getLongVersionCode(info))
    }

    @Test fun theInstalledVersionHasReleaseNotes() {
        val info = ctx.packageManager.getPackageInfo(ctx.packageName, 0)
        assertNotNull("no release notes for installed version ${info.versionName}", Changelog.forVersion(info.versionName))
    }

    @Test fun launcherIconAndLogoResourcesResolve() {
        assertTrue(R.drawable.bootforge_logo != 0)
        val pm = ctx.packageManager
        val ai = pm.getApplicationInfo(ctx.packageName, PackageManager.GET_META_DATA)
        assertTrue("application has no icon", ai.icon != 0)
        assertNotNull(pm.getApplicationIcon(ctx.packageName))
    }

    @Test fun aboutModelUsesRuntimeValuesAndOnlyHttpsLinks() {
        val m = buildAboutModel(
            appName = ctx.applicationInfo.loadLabel(ctx.packageManager).toString(), versionName = BuildConfig.VERSION_NAME,
            versionCode = BuildConfig.VERSION_CODE.toLong(), buildType = BuildConfig.BUILD_TYPE, applicationId = ctx.packageName,
            androidRelease = android.os.Build.VERSION.RELEASE, apiLevel = android.os.Build.VERSION.SDK_INT,
            engineVersion = if (NativeBridge.available) NativeBridge.nativeVersion() else null, year = 2026,
        )
        assertEquals("PatronHubDevs IT Services", m.publisher)
        assertTrue(m.publisherWebsite.startsWith("https://"))
        assertTrue(m.productWebsite == null || m.productWebsite.startsWith("https://"))
    }
}
