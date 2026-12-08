package io.github.nativeview.clipboard

import android.content.ClipData
import android.content.ClipDescription
import android.content.ClipboardManager
import android.content.Context
import android.net.Uri
import android.os.Build
import android.os.FileUriExposedException
import android.os.Handler
import android.os.Looper
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.ClipboardFormat
import io.github.nativeview.hybrid.HybridClipboardHost
import io.github.nativeview.hybrid.RichClipboardPayload
import java.io.File
import java.io.FileInputStream
import java.io.IOException
import java.io.InputStream
import java.util.concurrent.Executor

/**
 * Native Android Direct-FFI clipboard leaf backed by [ClipboardManager].
 *
 * Supply [fileUriProvider] (e.g. `FileProvider.getUriForFile(...)`) to enable staging PNG images
 * and local file paths as `content://` URIs on Android API 24+; without it, clipboard image/file
 * writes from local paths fail honestly with [WireCodec.ModStatus.UNSUPPORTED] rather than
 * throwing [FileUriExposedException].
 */
class AndroidClipboardHost(
    context: Context,
    private val mainExecutor: Executor = defaultMainExecutor(),
    private val fileUriProvider: ((File) -> Uri)? = null,
    private val stagingDir: File? = null,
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

    private fun stagedPngFile(): File {
        val dir = stagingDir ?: appContext.cacheDir
        return File(dir, STAGED_PNG_NAME)
    }

    private fun deleteStagedPng() {
        val staged = stagedPngFile()
        if (staged.exists()) staged.delete()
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
        } catch (e: RuntimeException) {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.N && e is FileUriExposedException) {
                throw WireCodec.DirectException(
                    WireCodec.ModStatus.UNSUPPORTED.code,
                    "Android API 24+ forbids exposing file:// URIs on the clipboard: ${e.message}",
                )
            }
            throw e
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
        deleteStagedPng()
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
            deleteStagedPng()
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
        deleteStagedPng()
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
            ClipboardFormat.ImagePng -> desc.hasMimeType("image/png")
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
        val isFileScheme = uri.scheme.equals("file", ignoreCase = true)
        try {
            val stream = appContext.contentResolver.openInputStream(uri)
            if (stream != null) return stream
        } catch (e: SecurityException) {
            throw WireCodec.DirectException(
                WireCodec.ModStatus.PERMISSION_DENIED.code,
                "clipboard URI read denied: ${e.message}",
            )
        } catch (e: IOException) {
            if (!isFileScheme) {
                throw WireCodec.DirectException(
                    WireCodec.ModStatus.IO_ERROR.code,
                    "clipboard URI read failed: ${e.message}",
                )
            }
        }
        if (isFileScheme) {
            val path = Codecs.decodeLocalFileUri(uri.toString(), WireCodec.ModStatus.CODEC.code)
            val file = File(path)
            if (!file.isFile) return null
            return try {
                FileInputStream(file)
            } catch (e: SecurityException) {
                throw WireCodec.DirectException(
                    WireCodec.ModStatus.PERMISSION_DENIED.code,
                    "clipboard file read denied: ${e.message}",
                )
            } catch (e: IOException) {
                throw WireCodec.DirectException(
                    WireCodec.ModStatus.IO_ERROR.code,
                    "clipboard file read failed: ${e.message}",
                )
            }
        }
        return null
    }

    override fun readImagePng(surfaceToken: Long): ByteArray? {
        val clip = primaryClipOrNull() ?: return null
        if (clip.itemCount <= 0) return null
        val desc = clip.description
        if (desc == null || !desc.hasMimeType("image/png")) return null
        val uri = clip.getItemAt(0).uri ?: return null
        val stream = openUriStream(uri) ?: return null
        val bytes = try {
            stream.use { Codecs.readBounded(it, Codecs.MAX_IMAGE_PNG_BYTES) }
        } catch (e: WireCodec.DirectException) {
            throw e
        } catch (e: IOException) {
            throw WireCodec.DirectException(
                WireCodec.ModStatus.IO_ERROR.code,
                "clipboard PNG read failed: ${e.message}",
            )
        }
        if (!Codecs.hasPngSignature(bytes)) {
            throw WireCodec.DirectException(
                WireCodec.ModStatus.CODEC.code,
                "clipboard image/png content does not have a valid PNG signature",
            )
        }
        return bytes
    }

    override fun writeImagePng(surfaceToken: Long, png: ByteArray) {
        Codecs.validatePng(png)
        val provider = fileUriProvider ?: throw WireCodec.DirectException(
            WireCodec.ModStatus.UNSUPPORTED.code,
            "clipboard image write requires a content:// FileProvider URI provider",
        )
        val outFile = stagedPngFile()
        outFile.parentFile?.let { parent ->
            if (!parent.exists() && !parent.mkdirs() && !parent.exists()) {
                throw WireCodec.DirectException(
                    WireCodec.ModStatus.IO_ERROR.code,
                    "failed to create PNG staging directory: ${parent.name}",
                )
            }
        }
        try {
            outFile.writeBytes(png)
        } catch (e: IOException) {
            throw WireCodec.DirectException(
                WireCodec.ModStatus.IO_ERROR.code,
                "failed to stage PNG clipboard file: ${e.message}",
            )
        }
        val uri = try {
            provider(outFile)
        } catch (e: Throwable) {
            outFile.delete()
            throw e
        }
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.N &&
            uri.scheme.equals("file", ignoreCase = true)
        ) {
            outFile.delete()
            throw WireCodec.DirectException(
                WireCodec.ModStatus.UNSUPPORTED.code,
                "Android API 24+ forbids exposing file:// URIs on the clipboard",
            )
        }
        val clip = ClipData(
            ClipDescription("nv", arrayOf("image/png")),
            ClipData.Item(uri),
        )
        try {
            setClip(clip)
        } catch (e: Throwable) {
            outFile.delete()
            throw e
        }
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
            if (out.size >= Codecs.MAX_FILE_LIST_COUNT) {
                throw WireCodec.DirectException(
                    WireCodec.ModStatus.CODEC.code,
                    "clipboard file list exceeded ${Codecs.MAX_FILE_LIST_COUNT} entries",
                )
            }
            val rawUri = uri.toString()
            val entry = if (uri.scheme.equals("file", ignoreCase = true)) {
                Codecs.decodeLocalFileUri(rawUri, WireCodec.ModStatus.CODEC.code)
            } else {
                if (rawUri.indexOf('\u0000') >= 0) {
                    throw WireCodec.DirectException(
                        WireCodec.ModStatus.CODEC.code,
                        "clipboard URI contains NUL byte",
                    )
                }
                rawUri
            }
            if (entry.isNotEmpty()) out.add(entry)
        }
        if (out.isNotEmpty()) return out

        if (desc != null && desc.hasMimeType(ClipDescription.MIMETYPE_TEXT_URILIST)) {
            val raw = clip.getItemAt(0).text?.toString() ?: return null
            for (rawLine in raw.lineSequence()) {
                val line = rawLine.trim()
                if (line.isEmpty() || line.startsWith('#')) continue
                if (out.size >= Codecs.MAX_FILE_LIST_COUNT) {
                    throw WireCodec.DirectException(
                        WireCodec.ModStatus.CODEC.code,
                        "clipboard uri-list exceeded ${Codecs.MAX_FILE_LIST_COUNT} entries",
                    )
                }
                val entry = if (line.startsWith("file://", ignoreCase = true)) {
                    Codecs.decodeLocalFileUri(line, WireCodec.ModStatus.CODEC.code)
                } else {
                    if (line.indexOf('\u0000') >= 0) {
                        throw WireCodec.DirectException(
                            WireCodec.ModStatus.CODEC.code,
                            "clipboard uri-list entry contains NUL byte",
                        )
                    }
                    line
                }
                if (entry.isNotEmpty()) out.add(entry)
            }
            if (out.isNotEmpty()) return out
        }
        return null
    }

    private fun resolveFileWriteUri(entry: String): Uri {
        if (entry.startsWith("content://", ignoreCase = true)) {
            return Uri.parse(entry)
        }
        val localPath = if (entry.startsWith("file://", ignoreCase = true)) {
            Codecs.decodeLocalFileUri(entry, WireCodec.ModStatus.INVALID_ARG.code)
        } else {
            entry
        }
        val provider = fileUriProvider ?: throw WireCodec.DirectException(
            WireCodec.ModStatus.UNSUPPORTED.code,
            "clipboard file write requires content:// URIs or a FileProvider URI provider",
        )
        val uri = provider(File(localPath))
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.N &&
            uri.scheme.equals("file", ignoreCase = true)
        ) {
            throw WireCodec.DirectException(
                WireCodec.ModStatus.UNSUPPORTED.code,
                "Android API 24+ forbids exposing file:// URIs on the clipboard",
            )
        }
        return uri
    }

    override fun writeFiles(surfaceToken: Long, paths: List<String>) {
        Codecs.validateFiles(paths)
        val uris = paths.map { resolveFileWriteUri(it) }
        val clip = ClipData(
            ClipDescription("nv", arrayOf(ClipDescription.MIMETYPE_TEXT_URILIST)),
            ClipData.Item(uris[0]),
        )
        for (i in 1 until uris.size) {
            clip.addItem(ClipData.Item(uris[i]))
        }
        setClip(clip)
        deleteStagedPng()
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
        private const val STAGED_PNG_NAME = "nv_clipboard.png"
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
