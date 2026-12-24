package io.github.nativeview.filesystem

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
import io.github.nativeview.host.HybridRuntime
import io.github.nativeview.host.WireCodec
import io.github.nativeview.host.DirectException
import io.github.nativeview.hybrid.AccessMode
import io.github.nativeview.hybrid.FileFilter
import io.github.nativeview.hybrid.FilePickerOptions
import io.github.nativeview.hybrid.FilesystemCapabilities
import io.github.nativeview.hybrid.FilesystemProvider
import io.github.nativeview.hybrid.GrantState
import io.github.nativeview.hybrid.SaveFileOptions
import io.github.nativeview.hybrid.StandardPathKind
import java.io.File
import java.util.Locale
import java.util.concurrent.Executor
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicInteger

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
    @Volatile private var singleCb: ((Uri?) -> Unit)? = null
    @Volatile private var multiCb: ((List<Uri>) -> Unit)? = null
    @Volatile private var treeCb: ((Uri?) -> Unit)? = null
    @Volatile private var createCb: ((Uri?) -> Unit)? = null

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
    private var pickerDelegate: DocumentPickerDelegate? = null,
    private val mainExecutor: Executor = Handler(Looper.getMainLooper()).let { h ->
        HybridRuntime.sameThreadOrPost({ Looper.myLooper() == h.looper }) { h.post(it) }
    },
    private val ioExecutor: Executor = defaultIoExecutor,
) : FilesystemProvider {
    private val appContext: Context = context.applicationContext ?: context
    private val lock = Any()
    private val activeCancel = HashMap<Long, () -> Unit>()
    private val activeIoCancel = HashMap<Long, AtomicBoolean>()

    fun attachPicker(delegate: DocumentPickerDelegate?) {
        val prevDelegate: DocumentPickerDelegate?
        val toCancel: List<() -> Unit>
        synchronized(lock) {
            if (pickerDelegate === delegate) return
            prevDelegate = pickerDelegate
            pickerDelegate = delegate
            if (prevDelegate != null) {
                toCancel = activeCancel.values.toList()
                activeCancel.clear()
            } else {
                toCancel = emptyList()
            }
        }
        prevDelegate?.clearCallbacks()
        for (cb in toCancel) cb()
    }

    override fun capabilities(surfaceToken: Long): FilesystemCapabilities {
        val hasPicker = synchronized(lock) { pickerDelegate != null }
        return FilesystemCapabilities(
            supportsAppStorage = true,
            supportsUserDirs = true,
            supportsPickFiles = hasPicker,
            supportsPickDirectories = hasPicker,
            supportsSaveInPlace = hasPicker,
            supportsFileIo = true,
            supportsPersistableGrants = true,
            supportsRawPaths = false,
        )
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
            throw DirectException(
                WireCodec.ModStatus.IO_ERROR.code,
                "failed to create standard directory: ${dir.absolutePath}",
            )
        }
        return dir.absolutePath
    }

    private fun <T> runPickerRequest(
        requestId: Long,
        onDone: (Int, T?) -> Unit,
        launch: (DocumentPickerDelegate, (Int, T?) -> Unit) -> Unit,
    ) {
        val finish: (Int, T?) -> Unit = { status, value ->
            val owned = synchronized(lock) { activeCancel.remove(requestId) != null }
            if (owned) onDone(status, value)
        }
        // Only one SAF system picker can be active at a time; cancel any superseded in-flight
        // request cleanly so no pending slot leaks in `activeCancel` or `DirectAsyncSlab`.
        val superseded: List<() -> Unit>
        val hasPicker: Boolean
        synchronized(lock) {
            if (pickerDelegate == null) {
                hasPicker = false
                superseded = emptyList()
            } else {
                hasPicker = true
                superseded = activeCancel.values.toList()
                activeCancel.clear()
                activeCancel[requestId] = { onDone(WireCodec.ModStatus.CANCELLED.code, null) }
            }
        }
        if (!hasPicker) {
            onDone(WireCodec.ModStatus.UNSUPPORTED.code, null)
            return
        }
        for (cb in superseded) cb()

        mainExecutor.execute {
            val activePicker = synchronized(lock) {
                if (!activeCancel.containsKey(requestId)) return@execute
                pickerDelegate
            }
            if (activePicker == null) {
                finish(WireCodec.ModStatus.UNSUPPORTED.code, null)
                return@execute
            }
            try {
                launch(activePicker, finish)
            } catch (_: Exception) {
                finish(WireCodec.ModStatus.IO_ERROR.code, null)
            }
        }
    }

    override fun pickFiles(
        surfaceToken: Long,
        requestId: Long,
        opts: FilePickerOptions,
        onDone: (Int, List<String>?) -> Unit,
    ) {
        runPickerRequest(requestId, onDone) { picker, finish ->
            // `pick_files` returns `Result<Vec<String>, NvModStatus>` (non-optional), so user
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
        }
    }

    override fun saveFile(
        surfaceToken: Long,
        requestId: Long,
        opts: SaveFileOptions,
        onDone: (Int, String?) -> Unit,
    ) {
        runPickerRequest(requestId, onDone) { picker, finish ->
            val suggested = opts.defaultName?.takeIf { it.isNotBlank() } ?: "untitled"
            val mimes = mimeTypesFor(opts.filters)
            val mime = if (mimes.size == 1) mimes[0] else "*/*"
            picker.launchCreateDocument(suggested, mime) { uri ->
                finish(WireCodec.ModStatus.OK.code, uri?.toString())
            }
        }
    }

    private fun runIoRequest(
        requestId: Long,
        onCancelled: () -> Unit,
        work: () -> Unit,
    ) {
        val cancelFlag = AtomicBoolean(false)
        if (requestId != 0L) {
            synchronized(lock) { activeIoCancel[requestId] = cancelFlag }
        }
        ioExecutor.execute {
            val cancelled = if (requestId != 0L) {
                synchronized(lock) { activeIoCancel.remove(requestId) }
                cancelFlag.get()
            } else {
                false
            }
            if (cancelled) {
                onCancelled()
            } else {
                work()
            }
        }
    }

    override fun readFile(
        surfaceToken: Long,
        requestId: Long,
        uri: String,
        onDone: (Int, ByteArray?) -> Unit,
    ) = runIoRequest(requestId, { onDone(WireCodec.ModStatus.CANCELLED.code, null) }) {
        AndroidFileIo.readFile(appContext, uri, onDone)
    }

    override fun writeFile(
        surfaceToken: Long,
        requestId: Long,
        uri: String,
        data: ByteArray,
        onDone: (Int) -> Unit,
    ) = runIoRequest(requestId, { onDone(WireCodec.ModStatus.CANCELLED.code) }) {
        AndroidFileIo.writeFile(appContext, uri, data, onDone)
    }

    override fun deleteFile(
        surfaceToken: Long,
        requestId: Long,
        uri: String,
        onDone: (Int) -> Unit,
    ) = runIoRequest(requestId, { onDone(WireCodec.ModStatus.CANCELLED.code) }) {
        AndroidFileIo.deleteFile(appContext, uri, onDone)
    }

    override fun persistGrant(
        surfaceToken: Long,
        requestId: Long,
        uri: String,
        mode: AccessMode,
        onDone: (Int, String?) -> Unit,
    ) = runIoRequest(requestId, { onDone(WireCodec.ModStatus.CANCELLED.code, null) }) {
        AndroidFileIo.persistGrant(appContext, uri, mode, onDone)
    }

    override fun resolveGrant(
        surfaceToken: Long,
        requestId: Long,
        token: String,
        onDone: (Int, String?) -> Unit,
    ) = runIoRequest(requestId, { onDone(WireCodec.ModStatus.CANCELLED.code, null) }) {
        AndroidFileIo.resolveGrant(appContext, token, onDone)
    }

    override fun checkGrant(
        surfaceToken: Long,
        requestId: Long,
        uri: String,
        mode: AccessMode,
        onDone: (Int, GrantState?) -> Unit,
    ) = runIoRequest(requestId, { onDone(WireCodec.ModStatus.CANCELLED.code, null) }) {
        AndroidFileIo.checkGrant(appContext, uri, mode, onDone)
    }

    override fun requestGrant(
        surfaceToken: Long,
        requestId: Long,
        uri: String,
        mode: AccessMode,
        onDone: (Int, GrantState?) -> Unit,
    ) = runIoRequest(requestId, { onDone(WireCodec.ModStatus.CANCELLED.code, null) }) {
        AndroidFileIo.requestGrant(appContext, uri, mode, onDone)
    }

    override fun releaseGrant(
        surfaceToken: Long,
        requestId: Long,
        token: String,
        onDone: (Int) -> Unit,
    ) = runIoRequest(requestId, { onDone(WireCodec.ModStatus.CANCELLED.code) }) {
        AndroidFileIo.releaseGrant(appContext, token, onDone)
    }

    override fun cancel(surfaceToken: Long, requestId: Long) {
        val cancelAction: (() -> Unit)?
        val ioFlag: AtomicBoolean?
        synchronized(lock) {
            cancelAction = activeCancel.remove(requestId)
            ioFlag = activeIoCancel[requestId]
        }
        ioFlag?.set(true)
        cancelAction?.invoke()
    }

    companion object {
        private val ioThreadSeq = AtomicInteger(1)
        private val defaultIoExecutor: Executor = Executors.newCachedThreadPool { r ->
            Thread(r, "nv-filesystem-io-${ioThreadSeq.getAndIncrement()}").apply {
                isDaemon = true
            }
        }
        fun sanitizeExtension(raw: String): String? {
            var ext = raw.trim()
            if (ext.startsWith("*.")) ext = ext.substring(2)
            ext = ext.trimStart('.').lowercase(Locale.ROOT)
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

        fun mimeTypesFor(filters: List<FileFilter>): Array<String> {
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
