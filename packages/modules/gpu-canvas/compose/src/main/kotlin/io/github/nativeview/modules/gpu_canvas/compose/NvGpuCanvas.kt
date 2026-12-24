package io.github.nativeview.modules.gpu_canvas.compose

import android.os.Handler
import android.os.Looper
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntSize
import io.github.nativeview.modules.gpu_canvas.GpuSurfaceFrameStore
import java.util.function.IntConsumer
import kotlin.math.min
import kotlin.math.roundToInt

/**
 * Standalone Jetpack Compose GPU canvas surface subscribing directly to [GpuSurfaceFrameStore]
 * for [surfaceId]—no `NvSurfaceController`, `NvSceneView`, or `SceneReader` required.
 */
@Composable
fun NvGpuCanvas(
    surfaceId: Int,
    store: GpuSurfaceFrameStore = GpuSurfaceFrameStore.shared(),
    modifier: Modifier = Modifier,
    onFrameRevision: ((Long) -> Unit)? = null,
    overlay: @Composable BoxScope.() -> Unit = {},
) {
    val frameTick = remember(store, surfaceId) { mutableLongStateOf(0L) }

    DisposableEffect(store, surfaceId) {
        if (surfaceId == 0) {
            onDispose {}
        } else {
            val mainLooper = Looper.getMainLooper()
            val mainHandler = mainLooper?.let { Handler(it) }
            val observer = IntConsumer { updatedSurfaceId ->
                if (updatedSurfaceId != surfaceId) return@IntConsumer
                val bump: () -> Unit = {
                    val next = frameTick.longValue + 1L
                    frameTick.longValue = next
                    onFrameRevision?.invoke(next)
                }
                if (mainHandler != null && Looper.myLooper() != mainLooper) {
                    mainHandler.post(bump)
                } else {
                    bump()
                }
            }
            store.addObserver(observer)
            onDispose {
                store.removeObserver(observer)
            }
        }
    }

    Box(
        modifier.drawBehind {
            // Subscribe the draw phase to Direct-FFI frame-store updates without recomposing siblings.
            frameTick.longValue
            drawGpuSurfaceFrame(this, store, surfaceId)
        },
    ) {
        overlay()
    }
}

/** Draws the latest retained frame for [surfaceId] with `ImageFit::Contain` aspect-fit. */
fun drawGpuSurfaceFrame(scope: DrawScope, store: GpuSurfaceFrameStore, surfaceId: Int) {
    if (surfaceId == 0) return
    val frame = store.latest(surfaceId) ?: return
    val bmp = frame.bitmap ?: return
    if (bmp.isRecycled || bmp.width <= 0 || bmp.height <= 0) return
    val dstWidth = scope.size.width
    val dstHeight = scope.size.height
    if (dstWidth <= 0f || dstHeight <= 0f) return

    val scale = min(dstWidth / bmp.width.toFloat(), dstHeight / bmp.height.toFloat())
    val fitW = (bmp.width * scale).roundToInt().coerceAtLeast(1)
    val fitH = (bmp.height * scale).roundToInt().coerceAtLeast(1)
    val offsetX = ((dstWidth - fitW) * 0.5f).roundToInt()
    val offsetY = ((dstHeight - fitH) * 0.5f).roundToInt()

    scope.drawImage(
        image = bmp.asImageBitmap(),
        srcOffset = IntOffset.Zero,
        srcSize = IntSize(bmp.width, bmp.height),
        dstOffset = IntOffset(offsetX, offsetY),
        dstSize = IntSize(fitW, fitH),
    )
}
