package io.github.nativeview.video.compose

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.runtime.Composable
import androidx.compose.runtime.key
import androidx.compose.ui.Modifier
import androidx.compose.ui.viewinterop.AndroidView
import io.github.nativeview.video.AndroidVideoHost
import io.github.nativeview.video.VideoPlayerContainerView
import io.github.nativeview.video.VideoPlayerSpec
import io.github.nativeview.video.generated.NvVideoTables.Values.VideoResizeMode

/**
 * Standalone Jetpack Compose video player backed by [AndroidVideoHost] and [VideoPlayerContainerView].
 *
 * Mount directly in any Compose hierarchy with a session handle created by `VideoClient` or
 * [AndroidVideoHost]—no `NvSurfaceController` or `NvSceneView` required.
 */
@Composable
fun NvVideo(
    host: AndroidVideoHost,
    sessionId: Int = 0,
    fit: Int = VideoResizeMode.CONTAIN,
    controls: Boolean = true,
    posterUri: String = "",
    initialSrc: String = "",
    positionX: Float = 0.5f,
    positionY: Float = 0.5f,
    viewX: Float = 0f,
    viewY: Float = 0f,
    viewW: Float = 1f,
    viewH: Float = 1f,
    pip: Boolean = false,
    modifier: Modifier = Modifier,
    viewKey: Any = Unit,
    overlay: @Composable BoxScope.() -> Unit = {},
) {
    NvVideo(
        host = host,
        spec = VideoPlayerSpec(
            sessionId = sessionId,
            fit = fit,
            controls = controls,
            posterUri = posterUri,
            initialSrc = initialSrc,
            positionX = positionX,
            positionY = positionY,
            viewX = viewX,
            viewY = viewY,
            viewW = viewW,
            viewH = viewH,
            pip = pip,
        ),
        modifier = modifier,
        viewKey = viewKey,
        overlay = overlay,
    )
}

/**
 * Standalone Jetpack Compose video player accepting a typed [VideoPlayerSpec].
 */
@Composable
fun NvVideo(
    host: AndroidVideoHost,
    spec: VideoPlayerSpec,
    modifier: Modifier = Modifier,
    viewKey: Any = Unit,
    overlay: @Composable BoxScope.() -> Unit = {},
) {
    Box(modifier) {
        key(host, viewKey) {
            AndroidView(
                modifier = Modifier.matchParentSize(),
                factory = { VideoPlayerContainerView(it, host) },
                update = { it.present(spec) },
                onRelease = { it.detachAndCleanup() },
            )
        }
        overlay()
    }
}
