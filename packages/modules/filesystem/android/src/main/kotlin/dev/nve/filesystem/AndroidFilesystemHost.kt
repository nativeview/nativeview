package dev.nve.filesystem

import android.app.Activity
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Environment
import android.os.Handler
import android.os.Looper
import android.webkit.MimeTypeMap
import androidx.activity.ComponentActivity
import androidx.activity.result.ActivityResultLauncher
import androidx.activity.result.contract.ActivityResultContract
import androidx.activity.result.contract.ActivityResultContracts
import dev.nve.host.WireCodec
import dev.nve.hybrid.FileFilter
import dev.nve.hybrid.FilePickerOptions
import dev.nve.hybrid.HybridFilesystemHost
import dev.nve.hybrid.SaveFileOptions
import dev.nve.hybrid.StandardPathKind
import java.io.File
import java.util.concurrent.Executor

/**
 * Non-blocking Activity Result document picker delegate for [AndroidFilesystemHost].
 */
interface DocumentPickerDelegate {
    fun launchOpenSingle(mimeTypes: Array<String>, onResult: (Uri?) -> Unit)
    fun launchOpenMultiple(mimeTypes: Array<String>, onResult: (List<Uri>) -> Unit)
    fun launchOpenTree(onResult: (Uri?) -> Unit)
    fun launchCreateDocument(suggestedName: String, mimeType: String = "*/*", onResult: (Uri?) -> Unit)
    fun clearCallbacks() {}
}

private class CreateDocumentWithMimeContract : ActivityResultContract<Pair<String, String>, Uri?>() {
    override fun createIntent(context: Context, input: Pair<String, String>): Intent =
        Intent(Intent.ACTION_CREATE_DOCUMENT)
            .addCategory(Intent.CATEGORY_OPENABLE)
            .setType(input.first.ifEmpty { "*/*" })
            .putExtra(Intent.EXTRA_TITLE, input.second)

    override fun parseResult(resultCode: Int, intent: Intent?): Uri? =
        if (resultCode == Activity.RESULT_OK) intent?.data else null
}

/**
 * Registers SAF [ActivityResultContracts] launchers during `ComponentActivity.onCreate` (before
 * `STARTED`), bridging Android's Activity Result API cleanly without blocking the UI thread.
 */
class ActivityDocumentPickerDelegate(activity: ComponentActivity) : DocumentPickerDelegate {
    private var singleCb: ((Uri?) -> Unit)? = null
    private var multiCb: ((List<Uri>) -> Unit)? = null
    private var treeCb: ((Uri?) -> Unit)? = null
    private var createCb: ((Uri?) -> Unit)? = null

    private val openSingleLauncher: ActivityResultLauncher<Array<String>> =
        activity.registerForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
            val cb = singleCb
            singleCb = null
            cb?.invoke(uri)
        }

    private val openMultiLauncher: ActivityResultLauncher<Array<String>> =
        activity.registerForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { uris ->
            val cb = multiCb
            multiCb = null
            cb?.invoke(uris)
        }

    private val openTreeLauncher: ActivityResultLauncher<Uri?> =
        activity.registerForActivityResult(ActivityResultContracts.OpenDocumentTree()) { uri ->
            val cb = treeCb
            treeCb = null
            cb?.invoke(uri)
        }

    private val createDocLauncher: ActivityResultLauncher<Pair<String, String>> =
        activity.registerForActivityResult(CreateDocumentWithMimeContract()) { uri ->
            val cb = createCb
            createCb = null
            cb?.invoke(uri)
        }

    override fun launchOpenSingle(mimeTypes: Array<String>, onResult: (Uri?) -> Unit) {
        singleCb = onResult
        openSingleLauncher.launch(mimeTypes)
    }

    override fun launchOpenMultiple(mimeTypes: Array<String>, onResult: (List<Uri>) -> Unit) {
        multiCb = onResult
        openMultiLauncher.launch(mimeTypes)
    }

    override fun launchOpenTree(onResult: (Uri?) -> Unit) {
        treeCb = onResult
        openTreeLauncher.launch(null)
    }

    override fun launchCreateDocument(suggestedName: String, mimeType: String, onResult: (Uri?) -> Unit) {
        createCb = onResult
        createDocLauncher.launch(mimeType to suggestedName)
    }

    override fun clearCallbacks() {
        singleCb = null
        multiCb = null
        treeCb = null
        createCb = null
    }
}

/**
 * Native Android Direct-FFI filesystem leaf (`Context` standard paths + SAF document pickers).
 */
class AndroidFilesystemHost(
    context: Context,
    @Volatile private var pickerDelegate: DocumentPickerDelegate? = null,
    private val mainExecutor: Executor = defaultMainExecutor(),
) : HybridFilesystemHost {
    private val appContext: Context = context.applicationContext ?: context
    private val lock = Any()
    private val activeCancel = HashMap<Long, () -> Unit>()

    fun attachPicker(delegate: DocumentPickerDelegate?) {
        val prevDelegate: DocumentPickerDelegate?
        val toCancel: List<() -> Unit>
        synchronized(lock) {
            prevDelegate = pickerDelegate
            pickerDelegate = delegate
            if (delegate == null) {
                toCancel = activeCancel.values.toList()
                activeCancel.clear()
            } else {
                toCancel = emptyList()
            }
        }
        if (delegate == null) {
            prevDelegate?.clearCallbacks()
            for (cb in toCancel) cb()
        }
    }

    override fun standardPath(surfaceToken: Long, kind: StandardPathKind): String {
        val dir: File = when (kind) {
            StandardPathKind.Data -> appContext.filesDir
            StandardPathKind.Cache -> appContext.cacheDir
            StandardPathKind.Config -> File(appContext.filesDir, "config")
            StandardPathKind.Temp -> File(appContext.cacheDir, "tmp")
            StandardPathKind.Documents ->
                appContext.getExternalFilesDir(Environment.DIRECTORY_DOCUMENTS)
                    ?: File(appContext.filesDir, "documents")
            StandardPathKind.Downloads ->
                appContext.getExternalFilesDir(Environment.DIRECTORY_DOWNLOADS)
                    ?: File(appContext.filesDir, "downloads")
        }
        if (!dir.exists() && !dir.mkdirs() && !dir.exists()) {
            throw WireCodec.DirectException(
                WireCodec.ModStatus.IO_ERROR.code,
                "failed to create standard directory: ${dir.absolutePath}",
            )
        }
        return dir.absolutePath
    }

    override fun pickFiles(
        surfaceToken: Long,
        requestId: Long,
        opts: FilePickerOptions,
        onDone: (Int, List<String>?) -> Unit,
    ) {
        val picker = pickerDelegate
        if (picker == null) {
            onDone(WireCodec.ModStatus.UNSUPPORTED.code, null)
            return
        }
        val finish: (Int, List<String>?) -> Unit = { status, paths ->
            val owned = synchronized(lock) { activeCancel.remove(requestId) != null }
            if (owned) onDone(status, paths)
        }
        // Only one SAF system picker can be active at a time; cancel any superseded in-flight
        // request cleanly so no pending slot leaks in `activeCancel` or `DirectAsyncSlab`.
        val superseded: List<() -> Unit>
        synchronized(lock) {
            superseded = activeCancel.values.toList()
            activeCancel.clear()
            activeCancel[requestId] = { onDone(WireCodec.ModStatus.CANCELLED.code, null) }
        }
        for (cb in superseded) cb()

        mainExecutor.execute {
            val active = synchronized(lock) { activeCancel.containsKey(requestId) }
            if (!active) return@execute
            try {
                // `pick_files` returns `Result<Vec<String>, NveModStatus>` (non-optional), so user
                // dismissal MUST complete with `Ok(emptyList())` rather than `null`.
                if (opts.pickDirectories) {
                    picker.launchOpenTree { uri ->
                        val paths = if (uri == null) emptyList() else listOf(uri.toString())
                        finish(WireCodec.ModStatus.OK.code, paths)
                    }
                } else {
                    val mimes = mimeTypesFor(opts.filters)
                    if (opts.allowMultiple) {
                        picker.launchOpenMultiple(mimes) { uris ->
                            finish(WireCodec.ModStatus.OK.code, uris.map { it.toString() })
                        }
                    } else {
                        picker.launchOpenSingle(mimes) { uri ->
                            val paths = if (uri == null) emptyList() else listOf(uri.toString())
                            finish(WireCodec.ModStatus.OK.code, paths)
                        }
                    }
                }
            } catch (_: Throwable) {
                finish(WireCodec.ModStatus.IO_ERROR.code, null)
            }
        }
    }

    override fun saveFile(
        surfaceToken: Long,
        requestId: Long,
        opts: SaveFileOptions,
        onDone: (Int, String?) -> Unit,
    ) {
        val picker = pickerDelegate
        if (picker == null) {
            onDone(WireCodec.ModStatus.UNSUPPORTED.code, null)
            return
        }
        val finish: (Int, String?) -> Unit = { status, path ->
            val owned = synchronized(lock) { activeCancel.remove(requestId) != null }
            if (owned) onDone(status, path)
        }
        val superseded: List<() -> Unit>
        synchronized(lock) {
            superseded = activeCancel.values.toList()
            activeCancel.clear()
            activeCancel[requestId] = { onDone(WireCodec.ModStatus.CANCELLED.code, null) }
        }
        for (cb in superseded) cb()

        mainExecutor.execute {
            val active = synchronized(lock) { activeCancel.containsKey(requestId) }
            if (!active) return@execute
            try {
                val suggested = opts.defaultName?.takeIf { it.isNotBlank() } ?: "untitled"
                val mimes = mimeTypesFor(opts.filters)
                val mime = if (mimes.size == 1) mimes[0] else "*/*"
                picker.launchCreateDocument(suggested, mime) { uri ->
                    finish(WireCodec.ModStatus.OK.code, uri?.toString())
                }
            } catch (_: Throwable) {
                finish(WireCodec.ModStatus.IO_ERROR.code, null)
            }
        }
    }

    override fun cancel(surfaceToken: Long, requestId: Long) {
        val cancelAction = synchronized(lock) { activeCancel.remove(requestId) }
        cancelAction?.invoke()
    }

    companion object {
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

        internal fun sanitizeExtension(raw: String): String? {
            var ext = raw.trim()
            if (ext.startsWith("*.")) ext = ext.substring(2)
            ext = ext.trimStart('.').lowercase()
            if (ext.isEmpty()) return null
            for (ch in ext) {
                if (ch.code <= 0x20 || ch.code == 0x7F || ch == '/' || ch == '\\' ||
                    ch == ';' || ch == ':' || ch == '*' || ch == '?'
                ) {
                    return null
                }
            }
            return ext
        }

        internal fun mimeTypesFor(filters: List<FileFilter>): Array<String> {
            val out = LinkedHashSet<String>()
            val map = MimeTypeMap.getSingleton()
            for (f in filters) {
                for (rawExt in f.extensions) {
                    val trimmed = rawExt.trim()
                    if (trimmed == "*" || trimmed == "*.*") return arrayOf("*/*")
                    val ext = sanitizeExtension(trimmed) ?: continue
                    val mime = map?.getMimeTypeFromExtension(ext)
                    if (!mime.isNullOrEmpty()) out.add(mime)
                }
            }
            return if (out.isEmpty()) arrayOf("*/*") else out.toTypedArray()
        }
    }
}
