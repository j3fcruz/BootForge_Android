package com.patronhubdevs.bootforge

import java.net.URI

/** Fixed publisher identity (PatronHubDevs Official Android About Signature, standard 1.1). */
object Publisher {
    const val NAME = "PatronHubDevs IT Services"
    const val WEBSITE_LABEL = "Official Website"
    const val WEBSITE_URL = "https://patronhubdevs.com"
    const val TAGLINE = "CREATE. WRITE. VERIFY. BOOT."
}

/**
 * This product's own website. Deliberately null: no product URL has been assigned or verified, and the
 * standard forbids inventing one. Set it (an https URL) once PatronHubDevs assigns it; the About screen then
 * shows "Official Product Website" by itself.
 */
val PRODUCT_WEBSITE_URL: String? = null

/** Returns the URL only if it is a well-formed https URL with a host; null otherwise. */
fun safeHttpsUrl(url: String?): String? {
    if (url.isNullOrBlank()) return null
    val u = runCatching { URI(url.trim()) }.getOrNull() ?: return null
    if (!"https".equals(u.scheme, ignoreCase = true)) return null
    if (u.host.isNullOrBlank() || u.userInfo != null) return null
    return u.toString()
}

/** Everything the About screen shows, assembled from values the caller read from the system at runtime. */
data class AboutModel(
    val appName: String,
    val versionName: String,
    val buildNumber: String,
    val buildType: String,
    val applicationId: String,
    val publisher: String,
    val androidRelease: String,
    val apiLevel: Int,
    /** Null when the native engine could not be loaded: the row is then omitted, not faked. */
    val engineVersion: String?,
    val whatsNew: ReleaseNotes?,
    val productWebsite: String?,
    val publisherWebsite: String,
    val copyright: String,
)

fun copyrightLine(year: Int) = "© $year ${Publisher.NAME}. BootForge source code: MIT License. Third-party components keep their own licences."

fun buildAboutModel(
    appName: String,
    versionName: String?,
    versionCode: Long?,
    buildType: String,
    applicationId: String,
    androidRelease: String?,
    apiLevel: Int,
    engineVersion: String?,
    year: Int,
    productWebsite: String? = PRODUCT_WEBSITE_URL,
): AboutModel = AboutModel(
    appName = appName,
    versionName = versionName ?: "unavailable",
    buildNumber = versionCode?.toString() ?: "unavailable",
    buildType = buildType.replaceFirstChar { it.uppercase() },
    applicationId = applicationId,
    publisher = Publisher.NAME,
    androidRelease = androidRelease ?: "unavailable",
    apiLevel = apiLevel,
    engineVersion = engineVersion?.takeIf { it.isNotBlank() },
    whatsNew = Changelog.forVersion(versionName),
    productWebsite = safeHttpsUrl(productWebsite),
    publisherWebsite = Publisher.WEBSITE_URL,
    copyright = copyrightLine(year),
)
