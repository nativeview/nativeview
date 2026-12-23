package io.github.nativeview.modules.gpu_canvas.compose

import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.drawscope.DrawScope
import io.github.nativeview.compose.NvComponentSnapshot
import io.github.nativeview.compose.NvComposeNativeViewComponent
import io.github.nativeview.compose.NvNode
import io.github.nativeview.compose.NvResourceLookup
import io.github.nativeview.host.Key64
import io.github.nativeview.host.SceneReader
import io.github.nativeview.host.TableReader
import io.github.nativeview.modules.gpu_canvas.GpuSurfaceFrameStore
import io.github.nativeview.modules.gpu_canvas.generated.NvGpuCanvasTables

/** Compose-immutable snapshot of an `nv.gpu_surface` node captured during `NvSceneCapture`. */
@Immutable
data class NvGpuSurfaceSnapshot(
    val surfaceId: Int,
    val frameRev: Int,
    override val resourceId: Int = 0,
) : NvComponentSnapshot

/**
 * Thin Scene Adapter delegating `nv.gpu_surface` scene nodes to the standalone [NvGpuCanvas]
 * composable.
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
        NvGpuCanvas(
            surfaceId = surfaceId,
            store = store,
            modifier = modifier,
        ) {
            children()
        }
    }

    companion object {
        /** Draws the latest retained frame for [surfaceId] with `ImageFit::Contain` aspect-fit. */
        fun drawSurfaceFrame(scope: DrawScope, store: GpuSurfaceFrameStore, surfaceId: Int) {
            drawGpuSurfaceFrame(scope, store, surfaceId)
        }
    }
}
