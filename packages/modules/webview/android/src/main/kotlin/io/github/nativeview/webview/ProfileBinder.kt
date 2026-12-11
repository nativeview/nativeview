package io.github.nativeview.webview

import android.webkit.WebSettings
import android.webkit.WebView
import androidx.webkit.ProfileStore
import androidx.webkit.WebViewCompat
import androidx.webkit.WebViewFeature
import io.github.nativeview.host.WireCodec
import java.util.concurrent.atomic.AtomicLong

/** Abstraction over `androidx.webkit` multi-profile APIs (defaulting to [AndroidWebViewProfileBinder]). */
interface WebViewProfileBinder {
    fun isMultiProfileSupported(): Boolean
    fun setProfile(webView: WebView, profileName: String)
    fun deleteProfile(profileName: String)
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
}

/** Shared Android multi-profile isolation helper reused by [AndroidWebViewHost] and Flutter Android plugin. */
object WebViewProfileIsolation {
    private val ephemeralSeq = AtomicLong(0L)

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
                ?: throw WireCodec.DirectException(WireCodec.ModStatus.INVALID_ARG.code, "invalid WebView data_partition")
        }
        if ((ephemeral || validated != null) && !profileBinder.isMultiProfileSupported()) {
            throw WireCodec.DirectException(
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
        sessionId: Int,
        validatedPartition: String?,
        ephemeral: Boolean,
    ): String? {
        if (!ephemeral && validatedPartition == null) return null
        val ephemeralName = if (ephemeral) "nv_eph_${ephemeralSeq.incrementAndGet()}_$sessionId" else null
        val profileName = ephemeralName ?: "nv_part_$validatedPartition"
        try {
            profileBinder.setProfile(webView, profileName)
        } catch (t: Throwable) {
            webView.destroy()
            throw WireCodec.DirectException(
                WireCodec.ModStatus.UNSUPPORTED.code,
                "failed to bind WebView profile: ${t.message ?: t.javaClass.simpleName}",
            )
        }
        if (ephemeral) {
            webView.settings.cacheMode = WebSettings.LOAD_NO_CACHE
        }
        return ephemeralName
    }
}
