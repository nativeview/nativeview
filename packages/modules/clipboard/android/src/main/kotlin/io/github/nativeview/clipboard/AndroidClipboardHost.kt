package io.github.nativeview.clipboard

import android.content.ClipData
import android.content.ClipDescription
import android.content.ClipboardManager
import android.content.Context
import android.os.Build
import android.os.Handler
import android.os.Looper
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.ClipboardFormat
import io.github.nativeview.hybrid.HybridClipboardHost
import io.github.nativeview.hybrid.RichClipboardPayload
import java.util.concurrent.Executor

/**
 * Native Android Direct-FFI clipboard leaf backed by [ClipboardManager].
 */
class AndroidClipboardHost(
    context: Context,
    private val mainExecutor: Executor = defaultMainExecutor(),
) : HybridClipboardHost {
    private val appContext: Context = context.applicationContext ?: context
    private val lock = Any()
    private val cancelled = LinkedHashSet<Long>()

    private fun clipboardManager(): ClipboardManager =
        (appContext.getSystemService(Context.CLIPBOARD_SERVICE) as? ClipboardManager)
            ?: throw WireCodec.DirectException(
                WireCodec.ModStatus.UNSUPPORTED.code,
                "ClipboardManager unavailable",
            )

    override fun readText(surfaceToken: Long): String? {
        val cm = clipboardManager()
        val clip = try {
            cm.primaryClip
        } catch (e: SecurityException) {
            throw WireCodec.DirectException(
                WireCodec.ModStatus.PERMISSION_DENIED.code,
                "clipboard read denied: ${e.message}",
            )
        } ?: return null
        if (clip.itemCount <= 0) return null
        return try {
            clip.getItemAt(0).coerceToText(appContext)?.toString()
        } catch (e: SecurityException) {
            throw WireCodec.DirectException(
                WireCodec.ModStatus.PERMISSION_DENIED.code,
                "clipboard text coercion denied: ${e.message}",
            )
        }
    }

    override fun writeText(surfaceToken: Long, text: String) {
        if (text.indexOf('\u0000') >= 0) {
            throw WireCodec.DirectException(
                WireCodec.ModStatus.INVALID_ARG.code,
                "clipboard text must not contain NUL bytes",
            )
        }
        val cm = clipboardManager()
        try {
            cm.setPrimaryClip(ClipData.newPlainText("nv", text))
        } catch (e: SecurityException) {
            throw WireCodec.DirectException(
                WireCodec.ModStatus.PERMISSION_DENIED.code,
                "clipboard write denied: ${e.message}",
            )
        }
    }

    override fun hasText(surfaceToken: Long): Boolean {
        val cm = clipboardManager()
        val hasClip = try {
            cm.hasPrimaryClip()
        } catch (e: SecurityException) {
            throw WireCodec.DirectException(
                WireCodec.ModStatus.PERMISSION_DENIED.code,
                "clipboard query denied: ${e.message}",
            )
        }
        if (!hasClip) return false
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
            // Inspect `primaryClipDescription` ONLY on API 28+ (never `primaryClip`) so Android
            // 12+ does not show the "pasted from your clipboard" privacy toast on `hasText()`.
            val desc = try {
                cm.primaryClipDescription
            } catch (e: SecurityException) {
                throw WireCodec.DirectException(
                    WireCodec.ModStatus.PERMISSION_DENIED.code,
                    "clipboard description query denied: ${e.message}",
                )
            } ?: return false
            return desc.hasMimeType(ClipDescription.MIMETYPE_TEXT_PLAIN) ||
                desc.hasMimeType(ClipDescription.MIMETYPE_TEXT_HTML)
        }
        // API 24-27 `clear()` writes an empty plain-text ClipData because `clearPrimaryClip()` does
        // not exist; inspect coerced text so cleared clips accurately report `hasText() == false`.
        val text = readText(surfaceToken)
        return !text.isNullOrEmpty()
    }

    override fun clear(surfaceToken: Long) {
        val cm = clipboardManager()
        try {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
                cm.clearPrimaryClip()
            } else {
                cm.setPrimaryClip(ClipData.newPlainText("", ""))
            }
        } catch (e: SecurityException) {
            throw WireCodec.DirectException(
                WireCodec.ModStatus.PERMISSION_DENIED.code,
                "clipboard clear denied: ${e.message}",
            )
        }
    }

    override fun readTextAsync(
        surfaceToken: Long,
        requestId: Long,
        onDone: (Int, String?) -> Unit,
    ) {
        val alreadyCancelled = synchronized(lock) { cancelled.remove(requestId) }
        if (alreadyCancelled) return

        mainExecutor.execute {
            val dropped = synchronized(lock) { cancelled.remove(requestId) }
            if (dropped) return@execute
            try {
                val text = readText(surfaceToken)
                onDone(WireCodec.ModStatus.OK.code, text)
            } catch (e: WireCodec.DirectException) {
                onDone(e.statusCode(), null)
            } catch (_: Throwable) {
                onDone(WireCodec.ModStatus.INTERNAL_ERROR.code, null)
            }
        }
    }

    override fun writeTextAsync(
        surfaceToken: Long,
        requestId: Long,
        text: String,
        onDone: (Int) -> Unit,
    ) {
        val alreadyCancelled = synchronized(lock) { cancelled.remove(requestId) }
        if (alreadyCancelled) return

        mainExecutor.execute {
            val dropped = synchronized(lock) { cancelled.remove(requestId) }
            if (dropped) return@execute
            try {
                writeText(surfaceToken, text)
                onDone(WireCodec.ModStatus.OK.code)
            } catch (e: WireCodec.DirectException) {
                onDone(e.statusCode())
            } catch (_: Throwable) {
                onDone(WireCodec.ModStatus.INTERNAL_ERROR.code)
            }
        }
    }

    override fun readRich(surfaceToken: Long): RichClipboardPayload? {
        val cm = clipboardManager()
        val clip = try {
            cm.primaryClip
        } catch (e: SecurityException) {
            throw WireCodec.DirectException(
                WireCodec.ModStatus.PERMISSION_DENIED.code,
                "clipboard read denied: ${e.message}",
            )
        } ?: return null
        if (clip.itemCount <= 0) return null
        val item = clip.getItemAt(0)
        val desc = clip.description
        val isRtfOnly = desc != null &&
            (desc.hasMimeType("text/rtf") || desc.hasMimeType("application/rtf")) &&
            !desc.hasMimeType(ClipDescription.MIMETYPE_TEXT_PLAIN) &&
            !desc.hasMimeType(ClipDescription.MIMETYPE_TEXT_HTML)
        val html = item.htmlText
        val plain = if (isRtfOnly) null else try {
            item.text?.toString() ?: item.coerceToText(appContext)?.toString()
        } catch (e: SecurityException) {
            throw WireCodec.DirectException(
                WireCodec.ModStatus.PERMISSION_DENIED.code,
                "clipboard text coercion denied: ${e.message}",
            )
        }
        val rtf = if (isRtfOnly) item.text?.toString() else null
        if (plain == null && html == null && rtf == null) return null
        return RichClipboardPayload(plainText = plain, html = html, rtf = rtf)
    }

    override fun writeRich(surfaceToken: Long, payload: RichClipboardPayload) {
        if (payload.plainText == null && payload.html == null && payload.rtf == null) {
            throw WireCodec.DirectException(
                WireCodec.ModStatus.INVALID_ARG.code,
                "rich clipboard payload must contain at least one representation",
            )
        }
        for (value in listOf(payload.plainText, payload.html, payload.rtf)) {
            if (value != null && value.indexOf('\u0000') >= 0) {
                throw WireCodec.DirectException(
                    WireCodec.ModStatus.INVALID_ARG.code,
                    "clipboard text must not contain NUL bytes",
                )
            }
        }
        val cm = clipboardManager()
        val clip = when {
            payload.html != null -> ClipData.newHtmlText("nv", payload.plainText ?: "", payload.html)
            payload.plainText != null -> ClipData.newPlainText("nv", payload.plainText)
            else -> ClipData(
                ClipDescription("nv", arrayOf("text/rtf")),
                ClipData.Item(payload.rtf ?: ""),
            )
        }
        try {
            cm.setPrimaryClip(clip)
        } catch (e: SecurityException) {
            throw WireCodec.DirectException(
                WireCodec.ModStatus.PERMISSION_DENIED.code,
                "clipboard write denied: ${e.message}",
            )
        }
    }

    override fun hasFormat(surfaceToken: Long, format: ClipboardFormat): Boolean {
        if (format == ClipboardFormat.PlainText) return hasText(surfaceToken)
        val cm = clipboardManager()
        val hasClip = try {
            cm.hasPrimaryClip()
        } catch (e: SecurityException) {
            throw WireCodec.DirectException(
                WireCodec.ModStatus.PERMISSION_DENIED.code,
                "clipboard query denied: ${e.message}",
            )
        }
        if (!hasClip) return false
        val desc = try {
            cm.primaryClipDescription
        } catch (e: SecurityException) {
            throw WireCodec.DirectException(
                WireCodec.ModStatus.PERMISSION_DENIED.code,
                "clipboard description query denied: ${e.message}",
            )
        } ?: return false
        return when (format) {
            ClipboardFormat.PlainText -> desc.hasMimeType(ClipDescription.MIMETYPE_TEXT_PLAIN)
            ClipboardFormat.Html -> desc.hasMimeType(ClipDescription.MIMETYPE_TEXT_HTML)
            ClipboardFormat.Rtf -> desc.hasMimeType("text/rtf") || desc.hasMimeType("application/rtf")
        }
    }

    override fun readRichAsync(
        surfaceToken: Long,
        requestId: Long,
        onDone: (Int, RichClipboardPayload?) -> Unit,
    ) {
        val alreadyCancelled = synchronized(lock) { cancelled.remove(requestId) }
        if (alreadyCancelled) return

        mainExecutor.execute {
            val dropped = synchronized(lock) { cancelled.remove(requestId) }
            if (dropped) return@execute
            try {
                val rich = readRich(surfaceToken)
                onDone(WireCodec.ModStatus.OK.code, rich)
            } catch (e: WireCodec.DirectException) {
                onDone(e.statusCode(), null)
            } catch (_: Throwable) {
                onDone(WireCodec.ModStatus.INTERNAL_ERROR.code, null)
            }
        }
    }

    override fun writeRichAsync(
        surfaceToken: Long,
        requestId: Long,
        payload: RichClipboardPayload,
        onDone: (Int) -> Unit,
    ) {
        val alreadyCancelled = synchronized(lock) { cancelled.remove(requestId) }
        if (alreadyCancelled) return

        mainExecutor.execute {
            val dropped = synchronized(lock) { cancelled.remove(requestId) }
            if (dropped) return@execute
            try {
                writeRich(surfaceToken, payload)
                onDone(WireCodec.ModStatus.OK.code)
            } catch (e: WireCodec.DirectException) {
                onDone(e.statusCode())
            } catch (_: Throwable) {
                onDone(WireCodec.ModStatus.INTERNAL_ERROR.code)
            }
        }
    }

    override fun cancel(surfaceToken: Long, requestId: Long) {
        synchronized(lock) {
            if (cancelled.size >= MAX_CANCEL_TOMBSTONES) {
                val first = cancelled.iterator().next()
                cancelled.remove(first)
            }
            cancelled.add(requestId)
        }
    }

    companion object {
        private const val MAX_CANCEL_TOMBSTONES = 256

        private fun defaultMainExecutor(): Executor {
            val looper = Looper.getMainLooper()
            val handler = Handler(looper)
            return Executor { runnable ->
                if (Looper.myLooper() == looper) {
                    runnable.run()
                } else {
                    handler.post(runnable)
                }
            }
        }
    }
}
