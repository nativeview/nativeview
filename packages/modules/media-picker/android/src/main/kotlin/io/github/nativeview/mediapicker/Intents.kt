package io.github.nativeview.mediapicker

import android.content.ContentResolver
import android.content.Context
import android.content.Intent
import android.graphics.BitmapFactory
import android.net.Uri
import android.os.Build
import android.provider.MediaStore
import android.provider.OpenableColumns
import io.github.nativeview.hybrid.NvMediaPickerPolicy

/**
 * Pure Android SDK intent builders and metadata readers for zero-permission Tier 1
 * media picking (`MediaStore.ACTION_PICK_IMAGES`) and system camera capture
 * (`MediaStore.ACTION_IMAGE_CAPTURE` / `ACTION_VIDEO_CAPTURE`).
 */
object MediaPickerIntents {
    const val FILTER_IMAGES = 1
    const val FILTER_VIDEOS = 2
    const val FILTER_IMAGES_AND_VIDEOS = 3
    const val FILTER_LIVE_PHOTOS = 4

    const val CAPTURE_PHOTO = 1
    const val CAPTURE_VIDEO = 2

    const val FACING_UNSPECIFIED = 0
    const val FACING_BACK = 1
    const val FACING_FRONT = 2

    const val KIND_IMAGE = 1
    const val KIND_VIDEO = 2

    data class PickedItem(
        val assetId: String,
        val uriOrPath: String,
        val mimeType: String,
        val kind: Int,
        val width: Int,
        val height: Int,
        val durationMs: Long,
        val fileSizeBytes: Long,
        val thumbnailUri: String?,
    )

    /**
     * Builds a zero-permission Android Photo Picker intent (API 33+ `ACTION_PICK_IMAGES`
     * with `EXTRA_PICK_IMAGES_MAX`, falling back to `ACTION_GET_CONTENT` on older AOSP).
     */
    fun buildPickIntent(filter: Int, maxSelection: Int, ordered: Boolean): Intent {
        val mime = when (filter) {
            FILTER_IMAGES, FILTER_LIVE_PHOTOS -> "image/*"
            FILTER_VIDEOS -> "video/*"
            else -> "*/*"
        }
        return if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            Intent(MediaStore.ACTION_PICK_IMAGES).apply {
                if (mime != "*/*") type = mime
                val cap = MediaStore.getPickImagesMaxLimit()
                    .coerceAtMost(NvMediaPickerPolicy.MEDIA_PICKER_MAX_SELECTION)
                val limit = if (maxSelection == 0) cap else maxSelection.coerceIn(1, cap)
                if (limit > 1) {
                    putExtra(MediaStore.EXTRA_PICK_IMAGES_MAX, limit)
                }
                if (ordered && Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
                    putExtra("android.provider.extra.PICK_IMAGES_IN_ORDER", true)
                }
            }
        } else {
            Intent(Intent.ACTION_GET_CONTENT).apply {
                addCategory(Intent.CATEGORY_OPENABLE)
                type = mime
                if (filter == FILTER_IMAGES_AND_VIDEOS) {
                    putExtra(Intent.EXTRA_MIME_TYPES, arrayOf("image/*", "video/*"))
                }
                if (maxSelection != 1) {
                    putExtra(Intent.EXTRA_ALLOW_MULTIPLE, true)
                }
            }
        }
    }

    /**
     * Builds a zero-permission system camera capture intent writing to [outputUri].
     */
    fun buildCaptureIntent(
        mode: Int,
        facing: Int,
        maxVideoDurationSecs: Int,
        outputUri: Uri,
    ): Intent {
        val action = if (mode == CAPTURE_VIDEO) {
            MediaStore.ACTION_VIDEO_CAPTURE
        } else {
            MediaStore.ACTION_IMAGE_CAPTURE
        }
        return Intent(action).apply {
            putExtra(MediaStore.EXTRA_OUTPUT, outputUri)
            addFlags(Intent.FLAG_GRANT_WRITE_URI_PERMISSION or Intent.FLAG_GRANT_READ_URI_PERMISSION)
            if (mode == CAPTURE_VIDEO && maxVideoDurationSecs > 0) {
                putExtra(MediaStore.EXTRA_DURATION_LIMIT, maxVideoDurationSecs)
            }
            when (facing) {
                FACING_FRONT -> {
                    putExtra("android.intent.extras.CAMERA_FACING", 1)
                    putExtra("android.intent.extras.LENS_FACING_FRONT", 1)
                    putExtra("android.intent.extra.USE_FRONT_CAMERA", true)
                }
                FACING_BACK -> {
                    putExtra("android.intent.extras.CAMERA_FACING", 0)
                    putExtra("android.intent.extras.LENS_FACING_BACK", 1)
                    putExtra("android.intent.extra.USE_FRONT_CAMERA", false)
                }
            }
        }
    }

    /** Extracts all selected URIs from a completed picker result [Intent]. */
    fun extractUris(data: Intent?): List<Uri> {
        if (data == null) return emptyList()
        val out = mutableListOf<Uri>()
        val clip = data.clipData
        if (clip != null) {
            for (i in 0 until clip.itemCount) {
                clip.getItemAt(i)?.uri?.let(out::add)
            }
        } else {
            data.data?.let(out::add)
        }
        return out
    }

    /** Inspects a content URI without decoding full pixel buffers into RAM. */
    fun inspectUri(context: Context, uri: Uri): PickedItem {
        val cr: ContentResolver = context.contentResolver
        val mime = cr.getType(uri) ?: "image/jpeg"
        val isVideo = mime.startsWith("video/")
        var sizeBytes = 0L
        try {
            cr.query(uri, arrayOf(OpenableColumns.SIZE), null, null, null)?.use { cursor ->
                if (cursor.moveToFirst()) {
                    val idx = cursor.getColumnIndex(OpenableColumns.SIZE)
                    if (idx >= 0 && !cursor.isNull(idx)) sizeBytes = cursor.getLong(idx)
                }
            }
        } catch (_: Throwable) {
            // Ignore provider metadata query failures.
        }
        var width = 0
        var height = 0
        if (!isVideo) {
            try {
                cr.openInputStream(uri)?.use { stream ->
                    val opts = BitmapFactory.Options().apply { inJustDecodeBounds = true }
                    BitmapFactory.decodeStream(stream, null, opts)
                    if (opts.outWidth > 0 && opts.outHeight > 0) {
                        width = opts.outWidth
                        height = opts.outHeight
                    }
                }
            } catch (_: Throwable) {
                // Dimensions stay 0 if header cannot be decoded.
            }
        }
        val uriStr = uri.toString()
        return PickedItem(
            assetId = uriStr,
            uriOrPath = uriStr,
            mimeType = mime,
            kind = if (isVideo) KIND_VIDEO else KIND_IMAGE,
            width = width,
            height = height,
            durationMs = 0L,
            fileSizeBytes = sizeBytes,
            thumbnailUri = if (isVideo) null else uriStr,
        )
    }
}
