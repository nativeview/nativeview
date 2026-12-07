package io.github.nativeview.clipboard

import android.content.ClipData
import android.content.ClipDescription
import android.content.ClipboardManager
import android.content.Context
import android.net.Uri
import android.os.Build
import android.os.Handler
import android.os.Looper
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.ClipboardFormat
import io.github.nativeview.hybrid.HybridClipboardHost
import io.github.nativeview.hybrid.RichClipboardPayload
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.FileInputStream
import java.io.IOException
import java.io.InputStream
import java.net.URLDecoder
import java.util.concurrent.Executor

/**
 * Native Android Direct-FFI clipboard leaf backed by [ClipboardManager].
 */
class AndroidClipboardHost(
    context: Context,
    private val mainExecutor: Executor = defaultMainExecutor(),
    private val imageUriProvider: (File) -> Uri = { Uri.fromFile(it) },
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

    private inline fun <T> runAsyncOpt(
        requestId: Long,
        crossinline op: () -> T?,
        noinline onDone: (Int, T?) -> Unit,
    ) {
        val alreadyCancelled = synchronized(lock) { cancelled.remove(requestId) }
        if (alreadyCancelled) return

        mainExecutor.execute {
            val dropped = synchronized(lock) { cancelled.remove(requestId) }
            if (dropped) return@execute
            try {
                onDone(WireCodec.ModStatus.OK.code, op())
            } catch (e: WireCodec.DirectException) {
                onDone(e.statusCode(), null)
            } catch (_: Throwable) {
                onDone(WireCodec.ModStatus.INTERNAL_ERROR.code, null)
            }
        }
    }

    private inline fun runAsyncVoid(
        requestId: Long,
        crossinline op: () -> Unit,
        noinline onDone: (Int) -> Unit,
    ) {
        val alreadyCancelled = synchronized(lock) { cancelled.remove(requestId) }
        if (alreadyCancelled) return

        mainExecutor.execute {
            val dropped = synchronized(lock) { cancelled.remove(requestId) }
            if (dropped) return@execute
            try {
                op()
                onDone(WireCodec.ModStatus.OK.code)
            } catch (e: WireCodec.DirectException) {
                onDone(e.statusCode())
            } catch (_: Throwable) {
                onDone(WireCodec.ModStatus.INTERNAL_ERROR.code)
            }
        }
    }

    private fun primaryClipOrNull(): ClipData? {
        val cm = clipboardManager()
        return try {
            cm.primaryClip
        } catch (e: SecurityException) {
            throw WireCodec.DirectException(
                WireCodec.ModStatus.PERMISSION_DENIED.code,
                "clipboard read denied: ${e.message}",
            )
        }
    }

    private fun setClip(clip: ClipData) {
        val cm = clipboardManager()
        try {
            cm.setPrimaryClip(clip)
        } catch (e: SecurityException) {
            throw WireCodec.DirectException(
                WireCodec.ModStatus.PERMISSION_DENIED.code,
                "clipboard write denied: ${e.message}",
            )
        }
    }

    override fun readText(surfaceToken: Long): String? {
        val clip = primaryClipOrNull() ?: return null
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
        setClip(ClipData.newPlainText("nv", text))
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
    ) = runAsyncOpt(requestId, { readText(surfaceToken) }, onDone)

    override fun writeTextAsync(
        surfaceToken: Long,
        requestId: Long,
        text: String,
        onDone: (Int) -> Unit,
    ) = runAsyncVoid(requestId, { writeText(surfaceToken, text) }, onDone)

    override fun readRich(surfaceToken: Long): RichClipboardPayload? {
        val clip = primaryClipOrNull() ?: return null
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
        val clip = when {
            payload.html != null -> ClipData.newHtmlText("nv", payload.plainText ?: "", payload.html)
            payload.plainText != null -> ClipData.newPlainText("nv", payload.plainText)
            else -> ClipData(
                ClipDescription("nv", arrayOf("text/rtf")),
                ClipData.Item(payload.rtf ?: ""),
            )
        }
        setClip(clip)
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
            ClipboardFormat.ImagePng -> desc.hasMimeType("image/png") || desc.hasMimeType("image/*")
            ClipboardFormat.FileList -> desc.hasMimeType(ClipDescription.MIMETYPE_TEXT_URILIST)
        }
    }

    override fun readRichAsync(
        surfaceToken: Long,
        requestId: Long,
        onDone: (Int, RichClipboardPayload?) -> Unit,
    ) = runAsyncOpt(requestId, { readRich(surfaceToken) }, onDone)

    override fun writeRichAsync(
        surfaceToken: Long,
        requestId: Long,
        payload: RichClipboardPayload,
        onDone: (Int) -> Unit,
    ) = runAsyncVoid(requestId, { writeRich(surfaceToken, payload) }, onDone)

    private fun openUriStream(uri: Uri): InputStream? {
        try {
            val stream = appContext.contentResolver.openInputStream(uri)
            if (stream != null) return stream
        } catch (e: SecurityException) {
            throw WireCodec.DirectException(
                WireCodec.ModStatus.PERMISSION_DENIED.code,
                "clipboard URI read denied: ${e.message}",
            )
        } catch (_: IOException) {
            // Fall through to file:// direct open if applicable.
        }
        if (uri.scheme == "file") {
            val path = uri.path ?: return null
            val file = File(path)
            if (file.isFile) return FileInputStream(file)
        }
        return null
    }

    override fun readImagePng(surfaceToken: Long): ByteArray? {
        val clip = primaryClipOrNull() ?: return null
        if (clip.itemCount <= 0) return null
        val desc = clip.description
        val hasImageMime = desc != null &&
            (desc.hasMimeType("image/png") || desc.hasMimeType("image/*"))
        if (!hasImageMime) return null
        val uri = clip.getItemAt(0).uri ?: return null
        val stream = openUriStream(uri) ?: return null
        val bytes = try {
            stream.use { readBounded(it, MAX_IMAGE_PNG_BYTES) }
        } catch (e: WireCodec.DirectException) {
            throw e
        } catch (e: IOException) {
            throw WireCodec.DirectException(
                WireCodec.ModStatus.IO_ERROR.code,
                "clipboard PNG read failed: ${e.message}",
            )
        }
        if (!hasPngSignature(bytes)) {
            throw WireCodec.DirectException(
                WireCodec.ModStatus.CODEC.code,
                "clipboard image/png content does not have a valid PNG signature",
            )
        }
        return bytes
    }

    override fun writeImagePng(surfaceToken: Long, png: ByteArray) {
        validatePng(png)
        val outFile = File(appContext.cacheDir, "nv_clipboard.png")
        try {
            outFile.writeBytes(png)
        } catch (e: IOException) {
            throw WireCodec.DirectException(
                WireCodec.ModStatus.IO_ERROR.code,
                "failed to stage PNG clipboard file: ${e.message}",
            )
        }
        val uri = imageUriProvider(outFile)
        val clip = ClipData(
            ClipDescription("nv", arrayOf("image/png")),
            ClipData.Item(uri),
        )
        setClip(clip)
    }

    override fun readImagePngAsync(
        surfaceToken: Long,
        requestId: Long,
        onDone: (Int, ByteArray?) -> Unit,
    ) = runAsyncOpt(requestId, { readImagePng(surfaceToken) }, onDone)

    override fun writeImagePngAsync(
        surfaceToken: Long,
        requestId: Long,
        png: ByteArray,
        onDone: (Int) -> Unit,
    ) = runAsyncVoid(requestId, { writeImagePng(surfaceToken, png) }, onDone)

    override fun readFiles(surfaceToken: Long): List<String>? {
        val clip = primaryClipOrNull() ?: return null
        if (clip.itemCount <= 0) return null
        val desc = clip.description
        if (desc != null && (desc.hasMimeType("image/png") || desc.hasMimeType("image/*")) &&
            !desc.hasMimeType(ClipDescription.MIMETYPE_TEXT_URILIST)
        ) {
            return null
        }
        val out = ArrayList<String>(clip.itemCount)
        for (i in 0 until clip.itemCount) {
            val uri = clip.getItemAt(i).uri ?: continue
            if (out.size >= MAX_FILE_LIST_COUNT) {
                throw WireCodec.DirectException(
                    WireCodec.ModStatus.CODEC.code,
                    "clipboard file list exceeded $MAX_FILE_LIST_COUNT entries",
                )
            }
            val entry = if (uri.scheme == "file") uri.path else uri.toString()
            if (!entry.isNullOrEmpty()) out.add(entry)
        }
        if (out.isNotEmpty()) return out

        if (desc != null && desc.hasMimeType(ClipDescription.MIMETYPE_TEXT_URILIST)) {
            val raw = clip.getItemAt(0).text?.toString() ?: return null
            for (rawLine in raw.lineSequence()) {
                val line = rawLine.trim()
                if (line.isEmpty() || line.startsWith('#')) continue
                if (out.size >= MAX_FILE_LIST_COUNT) {
                    throw WireCodec.DirectException(
                        WireCodec.ModStatus.CODEC.code,
                        "clipboard uri-list exceeded $MAX_FILE_LIST_COUNT entries",
                    )
                }
                val entry = if (line.startsWith("file://")) {
                    val rest = line.removePrefix("file://").removePrefix("localhost")
                    URLDecoder.decode(rest, "UTF-8")
                } else {
                    line
                }
                if (entry.isNotEmpty()) out.add(entry)
            }
            if (out.isNotEmpty()) return out
        }
        return null
    }

    override fun writeFiles(surfaceToken: Long, paths: List<String>) {
        validateFiles(paths)
        val uris = paths.map { p ->
            if (p.startsWith("file://") || p.startsWith("content://")) {
                Uri.parse(p)
            } else {
                Uri.fromFile(File(p))
            }
        }
        val clip = ClipData(
            ClipDescription("nv", arrayOf(ClipDescription.MIMETYPE_TEXT_URILIST)),
            ClipData.Item(uris[0]),
        )
        for (i in 1 until uris.size) {
            clip.addItem(ClipData.Item(uris[i]))
        }
        setClip(clip)
    }

    override fun readFilesAsync(
        surfaceToken: Long,
        requestId: Long,
        onDone: (Int, List<String>?) -> Unit,
    ) = runAsyncOpt(requestId, { readFiles(surfaceToken) }, onDone)

    override fun writeFilesAsync(
        surfaceToken: Long,
        requestId: Long,
        paths: List<String>,
        onDone: (Int) -> Unit,
    ) = runAsyncVoid(requestId, { writeFiles(surfaceToken, paths) }, onDone)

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
        private const val MAX_IMAGE_PNG_BYTES = 64 * 1024 * 1024
        private const val MAX_FILE_LIST_COUNT = 4096
        private val PNG_SIGNATURE = byteArrayOf(
            0x89.toByte(), 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A,
        )

        private fun hasPngSignature(bytes: ByteArray): Boolean {
            if (bytes.size < PNG_SIGNATURE.size || bytes.size > MAX_IMAGE_PNG_BYTES) return false
            for (i in PNG_SIGNATURE.indices) {
                if (bytes[i] != PNG_SIGNATURE[i]) return false
            }
            return true
        }

        private fun validatePng(png: ByteArray) {
            if (!hasPngSignature(png)) {
                throw WireCodec.DirectException(
                    WireCodec.ModStatus.INVALID_ARG.code,
                    "clipboard PNG must start with 8-byte PNG signature and be <= 64 MiB",
                )
            }
        }

        private fun validateFiles(paths: List<String>) {
            if (paths.isEmpty() || paths.size > MAX_FILE_LIST_COUNT) {
                throw WireCodec.DirectException(
                    WireCodec.ModStatus.INVALID_ARG.code,
                    "clipboard file list must contain 1..=$MAX_FILE_LIST_COUNT paths",
                )
            }
            for (p in paths) {
                if (p.isEmpty() || p.indexOf('\u0000') >= 0) {
                    throw WireCodec.DirectException(
                        WireCodec.ModStatus.INVALID_ARG.code,
                        "clipboard file path must be non-empty and contain no NUL bytes",
                    )
                }
            }
        }

        private fun readBounded(stream: InputStream, maxBytes: Int): ByteArray {
            val out = ByteArrayOutputStream()
            val buf = ByteArray(16 * 1024)
            var total = 0
            while (true) {
                val n = stream.read(buf)
                if (n < 0) break
                total += n
                if (total > maxBytes) {
                    throw WireCodec.DirectException(
                        WireCodec.ModStatus.CODEC.code,
                        "clipboard payload exceeded $maxBytes bytes",
                    )
                }
                out.write(buf, 0, n)
            }
            return out.toByteArray()
        }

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
