package io.github.nativeview.modules.gpu_canvas.compose

import android.os.Handler
import android.os.Looper
import androidx.compose.foundation.layout.Box
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntSize
import io.github.nativeview.compose.NvComponentSnapshot
import io.github.nativeview.compose.NvComposeNativeViewComponent
import io.github.nativeview.compose.NvNode
import io.github.nativeview.compose.NvResourceLookup
import io.github.nativeview.host.Key64
import io.github.nativeview.host.SceneReader
import io.github.nativeview.host.TableReader
import io.github.nativeview.modules.gpu_canvas.GpuSurfaceFrameStore
import io.github.nativeview.modules.gpu_canvas.generated.NvGpuCanvasTables
import java.util.function.IntConsumer
import kotlin.math.min
import kotlin.math.roundToInt

/** Compose-immutable snapshot of an `nv.gpu_surface` node captured during `NvSceneCapture`. */
@Immutable
data class NvGpuSurfaceSnapshot(
    val surfaceId: Int,
    val frameRev: Int,
    override val resourceId: Int = 0,
) : NvComponentSnapshot

/**
 * Pluggable Jetpack Compose [NvComposeNativeViewComponent] for `nv.gpu_surface`.
 *
 * Subscribes via [DisposableEffect] to [GpuSurfaceFrameStore] so Direct-FFI frame publishes,
 * removals, and teardowns invalidate drawing automatically without leaking observers, and renders
 * the latest `Bitmap` or wrapped `HardwareBuffer` with `ImageFit::Contain` aspect-fit geometry.
 */
class NvGpuSurfaceComposeComponent(
    private val store: GpuSurfaceFrameStore = GpuSurfaceFrameStore.shared(),
) : NvComposeNativeViewComponent {
    override val tableKey: Key64 = NvGpuCanvasTables.GpuSurface.KEY

    override fun capture(
        scene: SceneReader,
        table: TableReader,
        nodeIndex: Int,
        resources: NvResourceLookup,
        prev: NvComponentSnapshot?,
        reusable: (Int) -> Boolean,
    ): NvComponentSnapshot {
        val row = scene.rowOf(table, nodeIndex)
        if (row < 0) return NvGpuSurfaceSnapshot(surfaceId = 0, frameRev = 0)
        val surfaceId = table.u32(row, NvGpuCanvasTables.GpuSurface.SURFACE_ID)
        val frameRev = table.u32(row, NvGpuCanvasTables.GpuSurface.FRAME_REV)
        val prevGpu = prev as? NvGpuSurfaceSnapshot
        if (prevGpu != null && prevGpu.surfaceId == surfaceId && prevGpu.frameRev == frameRev) {
            return prevGpu
        }
        return NvGpuSurfaceSnapshot(surfaceId = surfaceId, frameRev = frameRev)
    }

    @Composable
    override fun Content(
        node: NvNode,
        snapshot: NvComponentSnapshot,
        modifier: Modifier,
        children: @Composable () -> Unit,
    ) {
        val surface = snapshot as? NvGpuSurfaceSnapshot
        val surfaceId = surface?.surfaceId ?: 0
        val frameTick = remember(store, surfaceId) { mutableLongStateOf(0L) }

        DisposableEffect(store, surfaceId) {
            if (surfaceId == 0) {
                onDispose {}
            } else {
                val mainLooper = Looper.getMainLooper()
                val mainHandler = mainLooper?.let { Handler(it) }
                val observer = IntConsumer { updatedSurfaceId ->
                    if (updatedSurfaceId != surfaceId) return@IntConsumer
                    if (mainHandler != null && Looper.myLooper() != mainLooper) {
                        mainHandler.post { frameTick.longValue = frameTick.longValue + 1L }
                    } else {
                        frameTick.longValue = frameTick.longValue + 1L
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
                drawSurfaceFrame(this, store, surfaceId)
            },
        ) {
            children()
        }
    }

    companion object {
        /** Draws the latest retained frame for [surfaceId] with `ImageFit::Contain` aspect-fit. */
        fun drawSurfaceFrame(scope: DrawScope, store: GpuSurfaceFrameStore, surfaceId: Int) {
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
    }
}
