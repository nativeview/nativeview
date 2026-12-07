package io.github.nativeview.video

import io.github.nativeview.video.generated.NvVideoTables.Values.VideoResizeMode
import kotlin.math.roundToInt

/**
 * Pure aspect-ratio surface layout helper shared by Android Views ([VideoPlayerContainerView])
 * and Flutter PlatformViews (`VideoPlatformView`) without depending on `nativeview-backend-android`.
 */
object SurfaceSizing {
    @JvmStatic
    fun computeSurfaceSize(
        containerW: Int,
        containerH: Int,
        videoW: Int,
        videoH: Int,
        fitMode: Int,
    ): Pair<Int, Int> {
        val safeW = containerW.coerceAtLeast(0)
        val safeH = containerH.coerceAtLeast(0)
        if (fitMode == VideoResizeMode.FILL || fitMode == VideoResizeMode.COVER ||
            videoW <= 0 || videoH <= 0 || safeW == 0 || safeH == 0
        ) {
            return safeW to safeH
        }
        val containerAspect = safeW.toDouble() / safeH.toDouble()
        val videoAspect = videoW.toDouble() / videoH.toDouble()
        return if (videoAspect > containerAspect) {
            safeW to (safeW / videoAspect).roundToInt().coerceIn(1, safeH)
        } else {
            (safeH * videoAspect).roundToInt().coerceIn(1, safeW) to safeH
        }
    }
}
