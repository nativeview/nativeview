package io.github.nativeview.mediapicker.example

import io.github.nativeview.host.NvServiceRegistry
import io.github.nativeview.hybrid.EmbeddedPickerOptions
import io.github.nativeview.hybrid.MediaFilter
import io.github.nativeview.hybrid.MediaKind
import io.github.nativeview.hybrid.MediaPickerCapabilities
import io.github.nativeview.hybrid.MediaPickerClient
import io.github.nativeview.hybrid.MediaPickerDirectConstants
import io.github.nativeview.hybrid.MediaPickerOptions
import io.github.nativeview.hybrid.MediaPickerProvider
import io.github.nativeview.hybrid.PickedMedia
import io.github.nativeview.hybrid.SystemCaptureOptions
import kotlinx.coroutines.runBlocking

private class ExampleMediaPickerProvider : MediaPickerProvider {
    override fun capabilities(surfaceToken: Long) = MediaPickerCapabilities(
        supportsPhotoPicker = true,
        supportsMultiSelect = true,
        supportsOrderedSelection = true,
    )

    override fun pickMedia(
        surfaceToken: Long,
        requestId: Long,
        opts: MediaPickerOptions,
        onDone: (Int, List<PickedMedia>?) -> Unit,
    ) {
        onDone(
            0,
            listOf(
                PickedMedia(
                    assetId = "photo-1",
                    uriOrPath = "file:///tmp/photo-1.jpg",
                    mimeType = "image/jpeg",
                    kind = MediaKind.Image,
                    width = 1600,
                    height = 1200,
                ),
            ),
        )
    }

    override fun captureMedia(
        surfaceToken: Long,
        requestId: Long,
        opts: SystemCaptureOptions,
        onDone: (Int, PickedMedia?) -> Unit,
    ) = onDone(0, null)

    override fun openEmbedded(surfaceToken: Long, opts: EmbeddedPickerOptions): Int = 1
    override fun updateEmbedded(surfaceToken: Long, pickerId: Int, opts: EmbeddedPickerOptions) {}
    override fun deselectItems(surfaceToken: Long, pickerId: Int, assetIds: List<String>) {}
    override fun closeEmbedded(surfaceToken: Long, pickerId: Int) {}
}

fun main() = runBlocking {
    NvServiceRegistry.registerProvider(MediaPickerDirectConstants.SERVICE_ID, ExampleMediaPickerProvider())

    // #region quickstart
    val picker = MediaPickerClient()
    val caps = picker.capabilities()

    val picked = if (caps.supportsPhotoPicker) {
        picker.pickMedia(
            MediaPickerOptions(
                filter = MediaFilter.Images,
                maxSelection = 5,
                orderedSelection = true,
            ),
        )
    } else {
        emptyList()
    }
    // #endregion quickstart

    check(picked.size == 1 && picked[0].assetId == "photo-1")
    println("Kotlin MediaPickerClient example passed: count=${picked.size}")
}
