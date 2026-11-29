package dev.nve.filesystem

import android.content.Context
import android.net.Uri
import android.os.Environment
import android.webkit.MimeTypeMap
import androidx.activity.ComponentActivity
import androidx.activity.result.ActivityResultLauncher
import androidx.activity.result.contract.ActivityResultContracts
import dev.nve.host.WireCodec
import dev.nve.hybrid.FileFilter
import dev.nve.hybrid.FilePickerOptions
import dev.nve.hybrid.HybridFilesystemHost
import dev.nve.hybrid.SaveFileOptions
import dev.nve.hybrid.StandardPathKind
import java.io.File

/**
 * Non-blocking Activity Result document picker delegate for [AndroidFilesystemHost].
 */
interface DocumentPickerDelegate {
    fun launchOpenSingle(mimeTypes: Array<String>, onResult: (Uri?) -> Unit)
    fun launchOpenMultiple(mimeTypes: Array<String>, onResult: (List<Uri>) -> Unit)
    fun launchOpenTree(onResult: (Uri?) -> Unit)
    fun launchCreateDocument(suggestedName: String, onResult: (Uri?) -> Unit)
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

    private val createDocLauncher: ActivityResultLauncher<String> =
        activity.registerForActivityResult(ActivityResultContracts.CreateDocument("*/*")) { uri ->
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

    override fun launchCreateDocument(suggestedName: String, onResult: (Uri?) -> Unit) {
        createCb = onResult
        createDocLauncher.launch(suggestedName)
    }
}

/**
 * Native Android Direct-FFI filesystem leaf (`Context` standard paths + SAF document pickers).
 */
class AndroidFilesystemHost(
    context: Context,
    @Volatile private var pickerDelegate: DocumentPickerDelegate? = null,
) : HybridFilesystemHost {
    private val appContext: Context = context.applicationContext ?: context
    private val lock = Any()
    private val activeCancel = HashMap<Long, () -> Unit>()

    fun attachPicker(delegate: DocumentPickerDelegate?) {
        pickerDelegate = delegate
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
        synchronized(lock) {
            activeCancel[requestId] = { onDone(WireCodec.ModStatus.CANCELLED.code, null) }
        }
        try {
            if (opts.pickDirectories) {
                picker.launchOpenTree { uri ->
                    if (uri == null) {
                        finish(WireCodec.ModStatus.OK.code, null)
                    } else {
                        finish(WireCodec.ModStatus.OK.code, listOf(uri.toString()))
                    }
                }
            } else {
                val mimes = mimeTypesFor(opts.filters)
                if (opts.allowMultiple) {
                    picker.launchOpenMultiple(mimes) { uris ->
                        if (uris.isEmpty()) {
                            finish(WireCodec.ModStatus.OK.code, null)
                        } else {
                            finish(WireCodec.ModStatus.OK.code, uris.map { it.toString() })
                        }
                    }
                } else {
                    picker.launchOpenSingle(mimes) { uri ->
                        if (uri == null) {
                            finish(WireCodec.ModStatus.OK.code, null)
                        } else {
                            finish(WireCodec.ModStatus.OK.code, listOf(uri.toString()))
                        }
                    }
                }
            }
        } catch (_: Throwable) {
            finish(WireCodec.ModStatus.IO_ERROR.code, null)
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
        synchronized(lock) {
            activeCancel[requestId] = { onDone(WireCodec.ModStatus.CANCELLED.code, null) }
        }
        try {
            val suggested = opts.defaultName?.takeIf { it.isNotBlank() } ?: "untitled"
            picker.launchCreateDocument(suggested) { uri ->
                finish(WireCodec.ModStatus.OK.code, uri?.toString())
            }
        } catch (_: Throwable) {
            finish(WireCodec.ModStatus.IO_ERROR.code, null)
        }
    }

    override fun cancel(surfaceToken: Long, requestId: Long) {
        val cancelAction = synchronized(lock) { activeCancel.remove(requestId) }
        cancelAction?.invoke()
    }

    companion object {
        internal fun mimeTypesFor(filters: List<FileFilter>): Array<String> {
            val out = LinkedHashSet<String>()
            val map = MimeTypeMap.getSingleton()
            for (f in filters) {
                for (rawExt in f.extensions) {
                    val ext = rawExt.trim().trimStart('.').lowercase()
                    if (ext.isEmpty() || ext == "*") return arrayOf("*/*")
                    val mime = map?.getMimeTypeFromExtension(ext)
                    if (!mime.isNullOrEmpty()) out.add(mime)
                }
            }
            return if (out.isEmpty()) arrayOf("*/*") else out.toTypedArray()
        }
    }
}
