package io.github.nativeview.mediapicker

import android.app.Activity
import android.content.Context
import android.content.Intent
import android.net.Uri
import io.github.nativeview.host.DirectException
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.EmbeddedPickerOptions
import io.github.nativeview.hybrid.MediaPickerProvider
import io.github.nativeview.hybrid.MediaKind
import io.github.nativeview.hybrid.MediaPickerCapabilities
import io.github.nativeview.hybrid.MediaPickerOptions
import io.github.nativeview.hybrid.PickedMedia
import io.github.nativeview.hybrid.SystemCaptureOptions
import java.util.concurrent.ConcurrentHashMap

/**
 * Android Direct-FFI `media-picker` host implementing [MediaPickerProvider]:
 * - Tier 1 modal zero-permission photo picker (`MediaStore.ACTION_PICK_IMAGES`) & system camera
 *   capture (`MediaStore.ACTION_IMAGE_CAPTURE` / `ACTION_VIDEO_CAPTURE`).
 * - Tier 2 Android 14+/15+ embedded inline photo picker (`EmbeddedPhotoPickerRegistry`).
 *
 * [launchForResult] delivers `(resultCode, data)` so `ACTION_IMAGE_CAPTURE` with `EXTRA_OUTPUT`
 * (which returns `Activity.RESULT_OK` with `data == null`) is handled accurately.
 */
class AndroidMediaPickerHost(
    private val context: Context? = null,
    private val launchForResult: ((Intent, (resultCode: Int, data: Intent?) -> Unit) -> Unit)? = null,
    private val createCaptureOutputUri: ((mode: Int) -> Uri?)? = null,
    val embeddedRegistry: EmbeddedPhotoPickerRegistry? = null,
) : MediaPickerProvider {

    private val sessionOwners = ConcurrentHashMap<Int, Long>()

    override fun capabilities(surfaceToken: Long): MediaPickerCapabilities {
        val canLaunch = context != null && launchForResult != null
        return MediaPickerCapabilities(
            supportsPhotoPicker = canLaunch,
            supportsEmbeddedPicker = embeddedRegistry?.isEmbeddedSupported() == true,
            supportsSystemCamera = canLaunch && createCaptureOutputUri != null,
            supportsVideo = true,
            supportsMultiSelect = true,
            supportsOrderedSelection = true,
            reserved0 = 0,
            reserved1 = 0,
        )
    }

    override fun pickMedia(
        surfaceToken: Long,
        requestId: Long,
        opts: MediaPickerOptions,
        onDone: (Int, List<PickedMedia>?) -> Unit,
    ) {
        val launcher = launchForResult
        val ctx = context
        if (launcher == null || ctx == null) {
            onDone(WireCodec.ModStatus.UNSUPPORTED.code, null)
            return
        }
        val intent = MediaPickerIntents.buildPickIntent(
            filter = opts.filter.rawValue,
            maxSelection = opts.maxSelection.toInt(),
            ordered = opts.orderedSelection,
        )
        launcher(intent) { resultCode, data ->
            if (resultCode != Activity.RESULT_OK) {
                onDone(0, emptyList())
                return@launcher
            }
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
            onDone(WireCodec.ModStatus.UNSUPPORTED.code, null)
            return
        }
        val outUri = uriFactory(opts.mode.rawValue)
        if (outUri == null) {
            onDone(WireCodec.ModStatus.INTERNAL_ERROR.code, null)
            return
        }
        val intent = MediaPickerIntents.buildCaptureIntent(
            mode = opts.mode.rawValue,
            facing = opts.facing.rawValue,
            maxVideoDurationSecs = opts.maxVideoDurationSecs.toInt(),
            outputUri = outUri,
        )
        launcher(intent) { resultCode, _ ->
            if (resultCode != Activity.RESULT_OK) {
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
        val reg = embeddedRegistry ?: throw DirectException(WireCodec.ModStatus.UNSUPPORTED.code, "embedded picker unavailable")
        val id = reg.openSession(
            EmbeddedPhotoPickerRegistry.SessionConfig(
                filter = opts.filter.rawValue,
                maxSelection = opts.maxSelection.toInt(),
                orderedSelection = opts.orderedSelection,
                continuousSelection = opts.continuousSelection,
                accentColorRgba = opts.accentColorRgba.toInt(),
            ),
        )
        sessionOwners[id] = surfaceToken
        return id
    }

    override fun updateEmbedded(surfaceToken: Long, pickerId: Int, opts: EmbeddedPickerOptions) {
        val reg = embeddedRegistry ?: throw DirectException(WireCodec.ModStatus.UNSUPPORTED.code, "embedded picker unavailable")
        if (sessionOwners[pickerId] != surfaceToken) throw DirectException(WireCodec.ModStatus.NOT_FOUND.code, "picker session not found")
        if (!reg.updateSession(
                pickerId,
                EmbeddedPhotoPickerRegistry.SessionConfig(
                    filter = opts.filter.rawValue,
                    maxSelection = opts.maxSelection.toInt(),
                    orderedSelection = opts.orderedSelection,
                    continuousSelection = opts.continuousSelection,
                    accentColorRgba = opts.accentColorRgba.toInt(),
                ),
            )
        ) {
            throw DirectException(WireCodec.ModStatus.NOT_FOUND.code, "picker session not found")
        }
    }

    override fun deselectItems(surfaceToken: Long, pickerId: Int, assetIds: List<String>) {
        val reg = embeddedRegistry ?: throw DirectException(WireCodec.ModStatus.UNSUPPORTED.code, "embedded picker unavailable")
        if (sessionOwners[pickerId] != surfaceToken) throw DirectException(WireCodec.ModStatus.NOT_FOUND.code, "picker session not found")
        if (!reg.deselectItems(pickerId, assetIds)) {
            throw DirectException(WireCodec.ModStatus.NOT_FOUND.code, "picker session not found")
        }
    }

    override fun closeEmbedded(surfaceToken: Long, pickerId: Int) {
        val reg = embeddedRegistry ?: throw DirectException(WireCodec.ModStatus.UNSUPPORTED.code, "embedded picker unavailable")
        if (sessionOwners[pickerId] != surfaceToken) throw DirectException(WireCodec.ModStatus.NOT_FOUND.code, "picker session not found")
        sessionOwners.remove(pickerId)
        if (!reg.closeSession(pickerId)) {
            throw DirectException(WireCodec.ModStatus.NOT_FOUND.code, "picker session not found")
        }
    }

    override fun onSurfaceTeardown(surfaceToken: Long) {
        val reg = embeddedRegistry ?: return
        val owned = sessionOwners.entries.filter { it.value == surfaceToken }.map { it.key }
        for (id in owned) {
            sessionOwners.remove(id)
            reg.closeSession(id, reason = 2 /* HostDetached */)
        }
    }
}
