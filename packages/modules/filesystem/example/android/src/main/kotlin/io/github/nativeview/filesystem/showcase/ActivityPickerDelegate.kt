package io.github.nativeview.filesystem.showcase

import android.app.Activity
import android.content.Intent
import android.net.Uri
import io.github.nativeview.filesystem.DocumentPickerDelegate

/**
 * Pure Android SDK (`android.app.Activity`) implementation of [DocumentPickerDelegate] with zero
 * AndroidX dependencies, dispatching Storage Access Framework intents and forwarding
 * `onActivityResult` completions back into `AndroidFilesystemHost`.
 */
class ActivityPickerDelegate(
    private val activity: Activity,
) : DocumentPickerDelegate {
    @Volatile private var singleCb: ((Uri?) -> Unit)? = null
    @Volatile private var multiCb: ((List<Uri>) -> Unit)? = null
    @Volatile private var treeCb: ((Uri?) -> Unit)? = null
    @Volatile private var createCb: ((Uri?) -> Unit)? = null

    @Suppress("DEPRECATION")
    override fun launchOpenSingle(mimeTypes: Array<String>, onResult: (Uri?) -> Unit) {
        singleCb = onResult
        val intent = buildOpenDocumentIntent(mimeTypes, allowMultiple = false)
        try {
            activity.startActivityForResult(intent, REQ_OPEN_SINGLE)
        } catch (e: RuntimeException) {
            singleCb = null
            throw e
        }
    }

    @Suppress("DEPRECATION")
    override fun launchOpenMultiple(mimeTypes: Array<String>, onResult: (List<Uri>) -> Unit) {
        multiCb = onResult
        val intent = buildOpenDocumentIntent(mimeTypes, allowMultiple = true)
        try {
            activity.startActivityForResult(intent, REQ_OPEN_MULTIPLE)
        } catch (e: RuntimeException) {
            multiCb = null
            throw e
        }
    }

    @Suppress("DEPRECATION")
    override fun launchOpenTree(onResult: (Uri?) -> Unit) {
        treeCb = onResult
        val intent = Intent(Intent.ACTION_OPEN_DOCUMENT_TREE)
        try {
            activity.startActivityForResult(intent, REQ_OPEN_TREE)
        } catch (e: RuntimeException) {
            treeCb = null
            throw e
        }
    }

    @Suppress("DEPRECATION")
    override fun launchCreateDocument(
        suggestedName: String,
        mimeType: String,
        onResult: (Uri?) -> Unit,
    ) {
        createCb = onResult
        val intent = Intent(Intent.ACTION_CREATE_DOCUMENT)
            .addCategory(Intent.CATEGORY_OPENABLE)
            .setType(mimeType.ifEmpty { "*/*" })
            .putExtra(Intent.EXTRA_TITLE, suggestedName)
        try {
            activity.startActivityForResult(intent, REQ_CREATE_DOCUMENT)
        } catch (e: RuntimeException) {
            createCb = null
            throw e
        }
    }

    /**
     * Forwards `Activity.onActivityResult` to any matching in-flight SAF picker callback.
     * Returns `true` if `requestCode` belonged to this delegate.
     */
    fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?): Boolean {
        val ok = resultCode == Activity.RESULT_OK
        return when (requestCode) {
            REQ_OPEN_SINGLE -> {
                val cb = singleCb
                singleCb = null
                cb?.invoke(if (ok) data?.data else null)
                true
            }
            REQ_OPEN_MULTIPLE -> {
                val cb = multiCb
                multiCb = null
                cb?.invoke(if (ok) extractMultipleUris(data) else emptyList())
                true
            }
            REQ_OPEN_TREE -> {
                val cb = treeCb
                treeCb = null
                cb?.invoke(if (ok) data?.data else null)
                true
            }
            REQ_CREATE_DOCUMENT -> {
                val cb = createCb
                createCb = null
                cb?.invoke(if (ok) data?.data else null)
                true
            }
            else -> false
        }
    }

    override fun clearCallbacks() {
        singleCb = null
        multiCb = null
        treeCb = null
        createCb = null
    }

    private fun buildOpenDocumentIntent(mimeTypes: Array<String>, allowMultiple: Boolean): Intent {
        val normalized = if (mimeTypes.isEmpty()) arrayOf("*/*") else mimeTypes
        val intent = Intent(Intent.ACTION_OPEN_DOCUMENT)
            .addCategory(Intent.CATEGORY_OPENABLE)
            .setType(if (normalized.size == 1) normalized[0] else "*/*")
        if (normalized.size > 1) {
            intent.putExtra(Intent.EXTRA_MIME_TYPES, normalized)
        }
        if (allowMultiple) {
            intent.putExtra(Intent.EXTRA_ALLOW_MULTIPLE, true)
        }
        return intent
    }

    private fun extractMultipleUris(data: Intent?): List<Uri> {
        if (data == null) return emptyList()
        val out = ArrayList<Uri>()
        val clip = data.clipData
        if (clip != null) {
            for (i in 0 until clip.itemCount) {
                val uri = clip.getItemAt(i)?.uri
                if (uri != null) out.add(uri)
            }
        }
        if (out.isEmpty()) {
            data.data?.let { out.add(it) }
        }
        return out
    }

    companion object {
        const val REQ_OPEN_SINGLE = 0x5101
        const val REQ_OPEN_MULTIPLE = 0x5102
        const val REQ_OPEN_TREE = 0x5103
        const val REQ_CREATE_DOCUMENT = 0x5104
    }
}
