package dev.nve.linking

import android.app.Activity
import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import dev.nve.host.WireCodec
import dev.nve.hybrid.HybridLinkingHost
import dev.nve.hybrid.LinkingHostBridge

/**
 * Native Android Direct-FFI linking leaf (`Intent.ACTION_VIEW`, `PackageManager`, `onNewIntent`).
 */
class AndroidLinkingHost(
    private val context: Context,
    initialIntent: Intent? = null,
    private val urlEmitter: ((Long, String) -> Int)? = null,
) : HybridLinkingHost {
    private val lock = Any()
    private var storedInitialUrl: String? = initialIntent?.dataString?.takeIf { it.isNotEmpty() }
    @Volatile private var eventSinkFnPtr: Long = 0L

    fun attachEventSink(sinkFnPtr: Long) {
        eventSinkFnPtr = sinkFnPtr
    }

    fun detachEventSink() {
        eventSinkFnPtr = 0L
    }

    override fun openUrl(surfaceToken: Long, url: String) {
        val parsed = validateUrl(url)
        val intent = Intent(Intent.ACTION_VIEW, parsed).apply {
            addCategory(Intent.CATEGORY_BROWSABLE)
            if (context !is Activity) {
                addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            }
        }
        try {
            context.startActivity(intent)
        } catch (_: ActivityNotFoundException) {
            throw WireCodec.DirectException(WireCodec.ModStatus.UNSUPPORTED.code, "no activity handles URL")
        } catch (_: SecurityException) {
            throw WireCodec.DirectException(WireCodec.ModStatus.PERMISSION_DENIED.code, "permission denied opening URL")
        }
    }

    @Suppress("DEPRECATION")
    override fun canOpenUrl(surfaceToken: Long, url: String): Boolean {
        val parsed = validateUrl(url)
        val intent = Intent(Intent.ACTION_VIEW, parsed).apply {
            addCategory(Intent.CATEGORY_BROWSABLE)
        }
        val pm = context.packageManager ?: return false
        return if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            pm.resolveActivity(intent, PackageManager.ResolveInfoFlags.of(PackageManager.MATCH_DEFAULT_ONLY.toLong())) != null
        } else {
            pm.resolveActivity(intent, PackageManager.MATCH_DEFAULT_ONLY) != null
        }
    }

    override fun initialUrl(surfaceToken: Long): String? = synchronized(lock) { storedInitialUrl }

    fun setInitialUrl(url: String) {
        if (url.isEmpty()) return
        synchronized(lock) { storedInitialUrl = url }
    }

    /**
     * Forwards an incoming Android `onNewIntent` deep-link into `DirectEventHub`.
     */
    fun onNewIntent(intent: Intent?, targetToken: Long = 0L): Int {
        val url = intent?.dataString?.takeIf { it.isNotEmpty() } ?: return WireCodec.ModStatus.OK.code
        return handleIncomingUrl(url, targetToken)
    }

    fun handleIncomingUrl(url: String, targetToken: Long = 0L): Int {
        if (url.isEmpty()) return WireCodec.ModStatus.INVALID_ARG.code
        synchronized(lock) {
            if (storedInitialUrl == null) storedInitialUrl = url
        }
        urlEmitter?.let { return it(targetToken, url) }
        val fn = eventSinkFnPtr
        if (fn == 0L) return WireCodec.ModStatus.OK.code
        return LinkingHostBridge.emitUrlReceived(fn, 0L, targetToken, url)
    }

    companion object {
        private fun trimAsciiWhitespace(raw: String): String {
            var start = 0
            var end = raw.length
            while (start < end && (raw[start] == ' ' || raw[start] == '\t' || raw[start] == '\r' || raw[start] == '\n')) {
                start++
            }
            while (end > start && (raw[end - 1] == ' ' || raw[end - 1] == '\t' || raw[end - 1] == '\r' || raw[end - 1] == '\n')) {
                end--
            }
            return raw.substring(start, end)
        }

        internal fun validateUrl(raw: String): Uri {
            val trimmed = trimAsciiWhitespace(raw)
            if (trimmed.isEmpty()) {
                throw WireCodec.DirectException(WireCodec.ModStatus.INVALID_ARG.code, "empty URL")
            }
            for (ch in trimmed) {
                if (ch.code < 0x20 || ch.code == 0x7F) {
                    throw WireCodec.DirectException(WireCodec.ModStatus.INVALID_ARG.code, "URL contains control character")
                }
            }
            val colon = trimmed.indexOf(':')
            if (colon <= 0 || colon + 1 >= trimmed.length) {
                throw WireCodec.DirectException(WireCodec.ModStatus.INVALID_ARG.code, "URL missing scheme or target")
            }
            val first = trimmed[0]
            if (!((first in 'A'..'Z') || (first in 'a'..'z'))) {
                throw WireCodec.DirectException(WireCodec.ModStatus.INVALID_ARG.code, "invalid URL scheme start")
            }
            for (i in 1 until colon) {
                val c = trimmed[i]
                val ok = (c in 'A'..'Z') || (c in 'a'..'z') || (c in '0'..'9') || c == '+' || c == '-' || c == '.'
                if (!ok) {
                    throw WireCodec.DirectException(WireCodec.ModStatus.INVALID_ARG.code, "invalid URL scheme character")
                }
            }
            val uri = Uri.parse(trimmed)
            if (uri == null || uri.scheme.isNullOrEmpty()) {
                throw WireCodec.DirectException(WireCodec.ModStatus.INVALID_ARG.code, "unparseable URL")
            }
            return uri
        }
    }
}
