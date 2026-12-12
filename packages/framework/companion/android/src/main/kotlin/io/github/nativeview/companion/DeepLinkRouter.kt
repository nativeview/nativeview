package io.github.nativeview.companion

import android.content.Intent
import android.net.Uri
import io.github.nativeview.compose.NvHostActivity
import java.util.Locale

/**
 * Canonical Android `Intent` -> Companion URI router for `nv://open`, `nv://pair`, `nv://home`,
 * `https://nativeview.org/...` App Links, and legacy `pair_connect` / `pair_token` launch extras.
 */
object DeepLinkRouter {
    const val EXTRA_COMPANION_URL: String = "nv_companion_url"
    const val EXTRA_ALLOW_LOCAL_DEV: String = "nv_companion_allow_local_dev"
    const val APP_LINK_HOST: String = "nativeview.org"

    /**
     * Extracts a canonical Companion URI from [intent], or `null` when [intent] does not carry a
     * Companion navigation target (e.g. launcher icon launch, OAuth callback, or unrelated view).
     */
    fun extractUri(intent: Intent?, allowLocalDev: Boolean = false): String? {
        if (intent == null) return null
        if (isWebAuthCallback(intent.data)) return null

        intent.getStringExtra(EXTRA_COMPANION_URL)?.trim()?.takeIf { it.isNotEmpty() }?.let { raw ->
            return normalizeCandidate(raw, allowLocalDev)
        }

        // Legacy `nv dev` / `adb shell am start` pairing extras (`pair_connect`, `pair_token`).
        val pairConnect = intent.getStringExtra(NvHostActivity.EXTRA_PAIR_CONNECT)?.trim()
        if (!pairConnect.isNullOrEmpty()) {
            val pairToken = intent.getStringExtra(NvHostActivity.EXTRA_PAIR_TOKEN)?.trim().orEmpty()
            return buildPairExtraUri(pairConnect, pairToken)
        }

        val action = intent.action
        val data = intent.data ?: return null
        if (action != null && action != Intent.ACTION_VIEW) return null
        return classifyUri(data, allowLocalDev)
    }

    /** Returns `true` if [uri] is an OAuth / `web-auth` callback (`nv-auth://...`). */
    fun isWebAuthCallback(uri: Uri?): Boolean =
        uri != null && "nv-auth".equals(uri.scheme, ignoreCase = true)

    internal fun classifyUri(uri: Uri, allowLocalDev: Boolean): String? {
        val scheme = uri.scheme?.lowercase(Locale.ROOT) ?: return null
        return when (scheme) {
            "nv" -> {
                val host = uri.host?.lowercase(Locale.ROOT) ?: return null
                when (host) {
                    "open", "pair", "home" -> uri.toString().trim()
                    else -> null
                }
            }
            "https" -> {
                if (uri.userInfo != null) return null
                val host = uri.host?.lowercase(Locale.ROOT) ?: return null
                val validSubdomain = host.endsWith(".$APP_LINK_HOST") &&
                    host.length > APP_LINK_HOST.length + 1 &&
                    !host.startsWith(".")
                if (host == APP_LINK_HOST || validSubdomain) {
                    uri.toString().trim()
                } else {
                    null
                }
            }
            "http" -> {
                if (!allowLocalDev) return null
                val host = uri.host?.lowercase(Locale.ROOT) ?: return null
                if (host == "127.0.0.1" || host == "localhost" || host == "::1" || host == "[::1]") {
                    uri.toString().trim()
                } else {
                    null
                }
            }
            else -> null
        }
    }

    private fun normalizeCandidate(raw: String, allowLocalDev: Boolean): String? {
        val parsed = runCatching { Uri.parse(raw) }.getOrNull() ?: return null
        return classifyUri(parsed, allowLocalDev)
    }

    private fun buildPairExtraUri(endpointOrUri: String, token: String): String {
        val parsed = runCatching { Uri.parse(endpointOrUri) }.getOrNull()
        if (parsed != null &&
            "nv".equals(parsed.scheme, ignoreCase = true) &&
            "pair".equals(parsed.host, ignoreCase = true)
        ) {
            if (token.isEmpty() || hasExactQueryKey(parsed.encodedQuery, "token")) {
                return endpointOrUri
            }
            return parsed.buildUpon()
                .appendQueryParameter("token", token)
                .build()
                .toString()
        }
        val builder = Uri.Builder()
            .scheme("nv")
            .authority("pair")
            .appendQueryParameter("endpoint", endpointOrUri)
        if (token.isNotEmpty()) {
            builder.appendQueryParameter("token", token)
        }
        return builder.build().toString()
    }

    private fun hasExactQueryKey(encodedQuery: String?, targetKey: String): Boolean {
        if (encodedQuery.isNullOrEmpty()) return false
        var start = 0
        val len = encodedQuery.length
        while (start <= len) {
            val amp = encodedQuery.indexOf('&', start).let { if (it < 0) len else it }
            val eq = encodedQuery.indexOf('=', start).let { if (it < 0 || it > amp) amp else it }
            val key = Uri.decode(encodedQuery.substring(start, eq))
            if (key == targetKey) return true
            start = amp + 1
        }
        return false
    }
}
