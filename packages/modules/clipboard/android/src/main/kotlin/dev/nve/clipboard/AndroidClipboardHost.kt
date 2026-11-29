package dev.nve.clipboard

import android.content.ClipData
import android.content.ClipDescription
import android.content.ClipboardManager
import android.content.Context
import android.os.Build
import android.os.Handler
import android.os.Looper
import dev.nve.host.WireCodec
import dev.nve.hybrid.HybridClipboardHost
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
        val clip = cm.primaryClip ?: return null
        if (clip.itemCount <= 0) return null
        return clip.getItemAt(0).coerceToText(appContext)?.toString()
    }

    override fun writeText(surfaceToken: Long, text: String) {
        val cm = clipboardManager()
        cm.setPrimaryClip(ClipData.newPlainText("nve", text))
    }

    override fun hasText(surfaceToken: Long): Boolean {
        val cm = clipboardManager()
        if (!cm.hasPrimaryClip()) return false
        val desc = cm.primaryClipDescription
        if (desc != null &&
            (desc.hasMimeType(ClipDescription.MIMETYPE_TEXT_PLAIN) ||
                desc.hasMimeType(ClipDescription.MIMETYPE_TEXT_HTML))
        ) {
            return true
        }
        return readText(surfaceToken) != null
    }

    override fun clear(surfaceToken: Long) {
        val cm = clipboardManager()
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
            cm.clearPrimaryClip()
        } else {
            cm.setPrimaryClip(ClipData.newPlainText("", ""))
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
