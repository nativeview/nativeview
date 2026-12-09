package io.github.nativeview.modules.gpu_canvas.compose

import androidx.compose.runtime.Immutable
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntSize
import io.github.nativeview.compose.NvComponentSnapshot
import io.github.nativeview.compose.NvComposeComponentPainter
import io.github.nativeview.compose.NvComposePaintComponent
import io.github.nativeview.compose.NvComposePaintLayer
import io.github.nativeview.compose.NvResourceLookup
import io.github.nativeview.host.Key64
import io.github.nativeview.host.SceneReader
import io.github.nativeview.host.TableReader
import io.github.nativeview.modules.gpu_canvas.GpuSurfaceFrameStore
import io.github.nativeview.modules.gpu_canvas.generated.NvGpuCanvasTables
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
 * Pluggable Jetpack Compose [NvComposePaintComponent] for `nv.gpu_surface`.
 *
 * Reads the latest frame from [GpuSurfaceFrameStore] (`Bitmap` copied from CPU RGBA8/BGRA8 or
 * wrapped `HardwareBuffer` on API 29+) and renders with `ImageFit::Contain` aspect-fit geometry.
 */
class NvGpuSurfaceComposeComponent(
    private val store: GpuSurfaceFrameStore = GpuSurfaceFrameStore.shared(),
) : NvComposePaintComponent {
    override val tableKey: Key64 = NvGpuCanvasTables.GpuSurface.KEY

    override val paintLayer: NvComposePaintLayer = NvComposePaintLayer.BEFORE_BORDERS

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

    override fun createPainter(): NvComposeComponentPainter = object : NvComposeComponentPainter {
        override fun draw(scope: DrawScope, snapshot: NvComponentSnapshot) {
            val surface = snapshot as? NvGpuSurfaceSnapshot ?: return
            if (surface.surfaceId == 0) return
            val frame = store.latest(surface.surfaceId) ?: return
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
