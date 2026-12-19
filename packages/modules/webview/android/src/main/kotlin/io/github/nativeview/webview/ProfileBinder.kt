package io.github.nativeview.webview

import android.webkit.WebSettings
import android.webkit.WebView
import androidx.webkit.ProfileStore
import androidx.webkit.WebViewCompat
import androidx.webkit.WebViewFeature
import io.github.nativeview.host.WireCodec
import io.github.nativeview.host.DirectException
import io.github.nativeview.host.Xxh64
import java.util.UUID
import java.util.concurrent.ConcurrentHashMap

/** Abstraction over `androidx.webkit` multi-profile APIs (defaulting to [AndroidWebViewProfileBinder]). */
interface WebViewProfileBinder {
    fun isMultiProfileSupported(): Boolean
    fun setProfile(webView: WebView, profileName: String)
    fun deleteProfile(profileName: String)
    fun listProfileNames(): List<String> = emptyList()
}

/** Real AndroidX WebKit multi-profile binder (`WebViewFeature.MULTI_PROFILE` + `WebViewCompat.setProfile`). */
object AndroidWebViewProfileBinder : WebViewProfileBinder {
    override fun isMultiProfileSupported(): Boolean =
        try {
            WebViewFeature.isFeatureSupported(WebViewFeature.MULTI_PROFILE)
        } catch (_: Throwable) {
            false
        }

    override fun setProfile(webView: WebView, profileName: String) {
        WebViewCompat.setProfile(webView, profileName)
    }

    override fun deleteProfile(profileName: String) {
        try {
            ProfileStore.getInstance().deleteProfile(profileName)
        } catch (_: Throwable) {
            // Best-effort cleanup after WebView destruction.
        }
    }

    override fun listProfileNames(): List<String> =
        try {
            ProfileStore.getInstance().allProfileNames
        } catch (_: Throwable) {
            emptyList()
        }
}

/** Shared Android multi-profile isolation helper reused by [AndroidWebViewHost] and Flutter Android plugin. */
object WebViewProfileIsolation {
    const val EPHEMERAL_PREFIX: String = "nv_eph_"
    private const val PARTITION_PREFIX: String = "nv_part_"
    private const val MAX_PREFIX_LEN: Int = 39
    private val HEX_CHARS: CharArray = "0123456789abcdef".toCharArray()
    private val activeEphemeralProfiles: MutableSet<String> = ConcurrentHashMap.newKeySet()

    /**
     * Formats a case-distinct, <= 64-byte, trailing-dot-safe persistent profile name
     * `nv_part_<lower_prefix>_<xxh64>` matching the C++ desktop hosts.
     */
    fun formatPartitionProfileName(partition: String): String {
        val hash = Xxh64.constId(partition)
        val prefixLen = minOf(partition.length, MAX_PREFIX_LEN)
        val sb = StringBuilder(PARTITION_PREFIX.length + prefixLen + 1 + 16)
        sb.append(PARTITION_PREFIX)
        for (i in 0 until prefixLen) {
            val ch = partition[i]
            sb.append(if (ch in 'A'..'Z') (ch.code + ('a'.code - 'A'.code)).toChar() else ch)
        }
        sb.append('_')
        for (shift in 60 downTo 0 step 4) {
            sb.append(HEX_CHARS[((hash ushr shift) and 0xFL).toInt()])
        }
        return sb.toString()
    }

    /**
     * Deletes orphaned `nv_eph_*` profiles left behind by a prior crash or OOM kill,
     * leaving all currently active ephemeral profiles and persistent `nv_part_*` profiles intact.
     */
    fun sweepOrphanedEphemeralProfiles(profileBinder: WebViewProfileBinder) {
        if (!profileBinder.isMultiProfileSupported()) return
        val existing = try {
            profileBinder.listProfileNames()
        } catch (_: Throwable) {
            return
        }
        for (name in existing) {
            if (name.startsWith(EPHEMERAL_PREFIX) && !activeEphemeralProfiles.contains(name)) {
                profileBinder.deleteProfile(name)
            }
        }
    }

    /** Validates [rawPartition] (if non-null) and verifies `MULTI_PROFILE` support before allocating a [WebView]. */
    fun prepareIsolation(
        profileBinder: WebViewProfileBinder,
        rawPartition: String?,
        ephemeral: Boolean,
    ): String? {
        val validated = if (rawPartition == null) {
            null
        } else {
            UrlPolicy.validateDataPartition(rawPartition)
                ?: throw DirectException(WireCodec.ModStatus.INVALID_ARG.code, "invalid WebView data_partition")
        }
        if ((ephemeral || validated != null) && !profileBinder.isMultiProfileSupported()) {
            throw DirectException(
                WireCodec.ModStatus.UNSUPPORTED.code,
                "Android WebView MULTI_PROFILE is unavailable for isolated/ephemeral sessions",
            )
        }
        return validated
    }

    /**
     * Binds an isolated `androidx.webkit` profile to [webView] when [ephemeral] or [validatedPartition] is set.
     * Returns the ephemeral profile name to delete on teardown, or `null` for persistent/default sessions.
     */
    fun bindProfile(
        profileBinder: WebViewProfileBinder,
        webView: WebView,
        validatedPartition: String?,
        ephemeral: Boolean,
    ): String? {
        if (!ephemeral && validatedPartition == null) return null
        val ephemeralName = if (ephemeral) "$EPHEMERAL_PREFIX${UUID.randomUUID()}" else null
        val profileName = ephemeralName ?: formatPartitionProfileName(validatedPartition!!)
        if (ephemeralName != null) {
            activeEphemeralProfiles.add(ephemeralName)
        }
        try {
            profileBinder.setProfile(webView, profileName)
        } catch (t: Throwable) {
            if (ephemeralName != null) {
                activeEphemeralProfiles.remove(ephemeralName)
            }
            webView.destroy()
            throw DirectException(
                WireCodec.ModStatus.UNSUPPORTED.code,
                "failed to bind WebView profile: ${t.message ?: t.javaClass.simpleName}",
            )
        }
        if (ephemeral) {
            webView.settings.cacheMode = WebSettings.LOAD_NO_CACHE
        }
        return ephemeralName
    }

    /** Unregisters and deletes an ephemeral profile after its [WebView] has been destroyed. */
    fun releaseEphemeralProfile(profileBinder: WebViewProfileBinder, profileName: String) {
        activeEphemeralProfiles.remove(profileName)
        profileBinder.deleteProfile(profileName)
    }
}
