package io.github.nativeview.video

import io.github.nativeview.mediafit.MediaFitPlacement
import io.github.nativeview.mediafit.generated.NvMediaFitValues
import io.github.nativeview.video.generated.NvVideoTables.Values.VideoResizeMode
import kotlin.math.roundToInt

/** Framed surface layout bounds inside a container (in pixels, relative to container content origin). */
data class FramedSurfaceBounds(val left: Int, val top: Int, val width: Int, val height: Int)

/**
 * Full two-layer framed layout: [clipLeft]/[clipTop]/[clipWidth]/[clipHeight] define the visible
 * clip window in container space (`dst_*`), while [imageLeft]/[imageTop]/[imageWidth]/[imageHeight]
 * define the full uncropped video surface rect (`image_*`) clipped by that window.
 */
data class FramedSurfaceLayout(
    val clipLeft: Int,
    val clipTop: Int,
    val clipWidth: Int,
    val clipHeight: Int,
    val imageLeft: Int,
    val imageTop: Int,
    val imageWidth: Int,
    val imageHeight: Int,
    val empty: Boolean = false,
)

/**
 * Shared aspect-ratio & framing surface layout helper backed by [MediaFitPlacement], used by
 * Android Views ([VideoPlayerContainerView]) and Flutter PlatformViews (`VideoPlatformView`).
 */
object SurfaceSizing {
    @JvmStatic
    fun videoFitToImageFit(fitMode: Int): Int = when (fitMode) {
        VideoResizeMode.COVER -> NvMediaFitValues.ImageFit.COVER
        VideoResizeMode.FILL -> NvMediaFitValues.ImageFit.FILL
        VideoResizeMode.NONE -> NvMediaFitValues.ImageFit.NONE
        VideoResizeMode.SCALE_DOWN -> NvMediaFitValues.ImageFit.SCALE_DOWN
        else -> NvMediaFitValues.ImageFit.CONTAIN
    }

    @JvmStatic
    fun computeFramedLayout(
        containerW: Int,
        containerH: Int,
        videoW: Int,
        videoH: Int,
        framing: MediaFitPlacement.Framing,
    ): FramedSurfaceLayout {
        val safeW = containerW.coerceAtLeast(0)
        val safeH = containerH.coerceAtLeast(0)
        if (safeW == 0 || safeH == 0) {
            return FramedSurfaceLayout(0, 0, 0, 0, 0, 0, 0, 0, empty = true)
        }
        if (videoW <= 0 || videoH <= 0) {
            return FramedSurfaceLayout(0, 0, safeW, safeH, 0, 0, safeW, safeH)
        }
        // Plain hardware-cropped COVER fills container bounds (MediaPlayer applies native center crop).
        if (framing.isPlain && framing.fit == NvMediaFitValues.ImageFit.COVER) {
            return FramedSurfaceLayout(0, 0, safeW, safeH, 0, 0, safeW, safeH)
        }
        val placed = MediaFitPlacement.compute(
            0f, 0f, safeW.toFloat(), safeH.toFloat(),
            videoW.toFloat(), videoH.toFloat(), framing,
        ) ?: return FramedSurfaceLayout(0, 0, 0, 0, 0, 0, 0, 0, empty = true)
        val cx = placed.dstX.roundToInt().coerceIn(0, safeW)
        val cy = placed.dstY.roundToInt().coerceIn(0, safeH)
        val cw = placed.dstW.roundToInt().coerceIn(1, (safeW - cx).coerceAtLeast(1))
        val ch = placed.dstH.roundToInt().coerceIn(1, (safeH - cy).coerceAtLeast(1))
        val ix = placed.imageX.roundToInt()
        val iy = placed.imageY.roundToInt()
        val iw = placed.imageW.roundToInt().coerceAtLeast(1)
        val ih = placed.imageH.roundToInt().coerceAtLeast(1)
        return FramedSurfaceLayout(cx, cy, cw, ch, ix, iy, iw, ih)
    }

    @JvmStatic
    fun computeFramedBounds(
        containerW: Int,
        containerH: Int,
        videoW: Int,
        videoH: Int,
        framing: MediaFitPlacement.Framing,
    ): FramedSurfaceBounds {
        val l = computeFramedLayout(containerW, containerH, videoW, videoH, framing)
        return if (l.empty) FramedSurfaceBounds(0, 0, 0, 0)
        else FramedSurfaceBounds(l.clipLeft, l.clipTop, l.clipWidth, l.clipHeight)
    }

    @JvmStatic
    fun computeSurfaceSize(
        containerW: Int,
        containerH: Int,
        videoW: Int,
        videoH: Int,
        fitMode: Int,
    ): Pair<Int, Int> {
        val b = computeFramedBounds(
            containerW,
            containerH,
            videoW,
            videoH,
            MediaFitPlacement.Framing.of(videoFitToImageFit(fitMode)),
        )
        return b.width to b.height
    }
}
