package io.github.nativeview.mediapicker

import android.content.Context
import android.content.Intent
import android.net.Uri
import io.github.nativeview.hybrid.EmbeddedPickerOptions
import io.github.nativeview.hybrid.HybridMediaPickerHost
import io.github.nativeview.hybrid.MediaKind
import io.github.nativeview.hybrid.MediaPickerCapabilities
import io.github.nativeview.hybrid.MediaPickerOptions
import io.github.nativeview.hybrid.PickedMedia
import io.github.nativeview.hybrid.SystemCaptureOptions

/**
 * Android Direct-FFI `media-picker` host implementing [HybridMediaPickerHost]:
 * - Tier 1 modal zero-permission photo picker (`MediaStore.ACTION_PICK_IMAGES`) & system camera
 *   capture (`MediaStore.ACTION_IMAGE_CAPTURE` / `ACTION_VIDEO_CAPTURE`) via an activity launcher.
 * - Tier 2 Android 14+/15+ embedded inline photo picker (`EmbeddedPhotoPickerProvider` + `SurfaceView`).
 */
class AndroidMediaPickerHost(
    private val context: Context? = null,
    private val launchForResult: ((Intent, (Intent?) -> Unit) -> Unit)? = null,
    private val createCaptureOutputUri: ((mode: Int) -> Uri?)? = null,
    val embeddedRegistry: EmbeddedPhotoPickerRegistry? = null,
) : HybridMediaPickerHost {

    override fun capabilities(surfaceToken: Long): MediaPickerCapabilities =
        MediaPickerCapabilities(
            supportsPhotoPicker = launchForResult != null,
            supportsEmbeddedPicker = embeddedRegistry?.isEmbeddedSupported() == true,
            supportsSystemCamera = launchForResult != null && createCaptureOutputUri != null,
            supportsVideo = true,
            supportsMultiSelect = true,
            supportsOrderedSelection = true,
            reserved0 = 0,
            reserved1 = 0,
        )

    override fun pickMedia(
        surfaceToken: Long,
        requestId: Long,
        opts: MediaPickerOptions,
        onDone: (Int, List<PickedMedia>?) -> Unit,
    ) {
        val launcher = launchForResult
        val ctx = context
        if (launcher == null || ctx == null) {
            onDone(4 /* Unsupported */, null)
            return
        }
        val intent = MediaPickerIntents.buildPickIntent(
            filter = opts.filter.rawValue,
            maxSelection = opts.maxSelection.toInt(),
            ordered = opts.orderedSelection,
        )
        launcher(intent) { data ->
            val uris = MediaPickerIntents.extractUris(data)
            val items = uris.map { uri ->
                val info = MediaPickerIntents.inspectUri(ctx, uri)
                PickedMedia(
                    assetId = info.assetId,
                    uriOrPath = info.uriOrPath,
                    mimeType = info.mimeType,
                    kind = MediaKind.fromRaw(info.kind),
                    width = info.width,
                    height = info.height,
                    durationMs = info.durationMs,
                    fileSizeBytes = info.fileSizeBytes,
                    thumbnailUri = info.thumbnailUri,
                )
            }
            onDone(0, items)
        }
    }

    override fun captureMedia(
        surfaceToken: Long,
        requestId: Long,
        opts: SystemCaptureOptions,
        onDone: (Int, PickedMedia?) -> Unit,
    ) {
        val launcher = launchForResult
        val ctx = context
        val uriFactory = createCaptureOutputUri
        if (launcher == null || ctx == null || uriFactory == null) {
            onDone(4 /* Unsupported */, null)
            return
        }
        val outUri = uriFactory(opts.mode.rawValue)
        if (outUri == null) {
            onDone(1 /* Internal */, null)
            return
        }
        val intent = MediaPickerIntents.buildCaptureIntent(
            mode = opts.mode.rawValue,
            facing = opts.facing.rawValue,
            maxVideoDurationSecs = opts.maxVideoDurationSecs.toInt(),
            outputUri = outUri,
        )
        launcher(intent) { data ->
            if (data == null) {
                onDone(0, null)
            } else {
                val info = MediaPickerIntents.inspectUri(ctx, outUri)
                onDone(
                    0,
                    PickedMedia(
                        assetId = info.assetId,
                        uriOrPath = info.uriOrPath,
                        mimeType = info.mimeType,
                        kind = MediaKind.fromRaw(info.kind),
                        width = info.width,
                        height = info.height,
                        durationMs = info.durationMs,
                        fileSizeBytes = info.fileSizeBytes,
                        thumbnailUri = info.thumbnailUri,
                    ),
                )
            }
        }
    }

    override fun openEmbedded(surfaceToken: Long, opts: EmbeddedPickerOptions): Int {
        val reg = embeddedRegistry ?: throw UnsupportedOperationException("embedded picker unavailable")
        return reg.openSession(
            EmbeddedPhotoPickerRegistry.SessionConfig(
                filter = opts.filter.rawValue,
                maxSelection = opts.maxSelection.toInt(),
                orderedSelection = opts.orderedSelection,
                continuousSelection = opts.continuousSelection,
                accentColorRgba = opts.accentColorRgba.toInt(),
            ),
        )
    }

    override fun updateEmbedded(surfaceToken: Long, pickerId: Int, opts: EmbeddedPickerOptions) {
        val reg = embeddedRegistry ?: throw UnsupportedOperationException("embedded picker unavailable")
        reg.updateSession(
            pickerId,
            EmbeddedPhotoPickerRegistry.SessionConfig(
                filter = opts.filter.rawValue,
                maxSelection = opts.maxSelection.toInt(),
                orderedSelection = opts.orderedSelection,
                continuousSelection = opts.continuousSelection,
                accentColorRgba = opts.accentColorRgba.toInt(),
            ),
        )
    }

    override fun deselectItems(surfaceToken: Long, pickerId: Int, assetIds: List<String>) {
        val reg = embeddedRegistry ?: throw UnsupportedOperationException("embedded picker unavailable")
        reg.deselectItems(pickerId, assetIds)
    }

    override fun closeEmbedded(surfaceToken: Long, pickerId: Int) {
        val reg = embeddedRegistry ?: throw UnsupportedOperationException("embedded picker unavailable")
        reg.closeSession(pickerId)
    }
}
