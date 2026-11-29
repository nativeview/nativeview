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
    private data class PendingEntry(val surfaceId: Int, val url: String)

    private val lock = Any()
    private var storedInitialUrl: String? = null
    private val pendingUrls = ArrayDeque<PendingEntry>(MAX_PENDING_URLS)
    @Volatile private var eventSinkFnPtr: Long = 0L

    init {
        initialIntent?.dataString?.takeIf { it.isNotEmpty() }?.let { raw ->
            try {
                val (trimmed, _) = validateUrlAndTrim(raw)
                storedInitialUrl = trimmed
                enqueueLocked(trimmed, 0)
            } catch (_: WireCodec.DirectException) {
            }
        }
    }

    private fun enqueueLocked(url: String, surfaceId: Int) {
        if (pendingUrls.size >= MAX_PENDING_URLS) {
            pendingUrls.removeFirst()
        }
        pendingUrls.addLast(PendingEntry(surfaceId, url))
    }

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

    override fun takePendingUrl(surfaceToken: Long): String? {
        val sid = surfaceIdOf(surfaceToken)
        return synchronized(lock) {
            val idx = pendingUrls.indexOfFirst { it.surfaceId == 0 || it.surfaceId == sid }
            if (idx >= 0) pendingUrls.removeAt(idx).url else null
        }
    }

    fun setInitialUrl(url: String) {
        val trimmed = try {
            validateUrlAndTrim(url).first
        } catch (_: WireCodec.DirectException) {
            return
        }
        synchronized(lock) {
            storedInitialUrl = trimmed
            enqueueLocked(trimmed, 0)
        }
    }

    /**
     * Forwards an incoming Android `onNewIntent` deep-link into `DirectEventHub` and the pending FIFO queue.
     */
    fun onNewIntent(intent: Intent?, targetToken: Long = 0L): Int {
        val url = intent?.dataString?.takeIf { it.isNotEmpty() } ?: return WireCodec.ModStatus.OK.code
        return handleIncomingUrl(url, targetToken)
    }

    fun handleIncomingUrl(url: String, targetToken: Long = 0L): Int {
        val trimmed = try {
            validateUrlAndTrim(url).first
        } catch (e: WireCodec.DirectException) {
            return e.statusCode()
        }
        val sid = surfaceIdOf(targetToken)
        synchronized(lock) {
            if (storedInitialUrl == null) storedInitialUrl = trimmed
            enqueueLocked(trimmed, sid)
        }
        urlEmitter?.let { return it(targetToken, trimmed) }
        val fn = eventSinkFnPtr
        if (fn == 0L) return WireCodec.ModStatus.OK.code
        return LinkingHostBridge.emitUrlReceived(fn, 0L, targetToken, trimmed)
    }

    companion object {
        const val MAX_PENDING_URLS = 16

        private fun surfaceIdOf(surfaceToken: Long): Int = (surfaceToken and 0xFFFF_FFFFL).toInt()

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

        internal fun validateUrlAndTrim(raw: String): Pair<String, Uri> {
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
            return trimmed to uri
        }

        internal fun validateUrl(raw: String): Uri = validateUrlAndTrim(raw).second
    }
}
