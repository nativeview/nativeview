package io.github.nativeview.modules.canvas.compose

import androidx.compose.runtime.Immutable
import androidx.compose.ui.graphics.drawscope.DrawScope
import io.github.nativeview.compose.NvComponentSnapshot
import io.github.nativeview.compose.NvComposeComponentPainter
import io.github.nativeview.compose.NvComposePaintComponent
import io.github.nativeview.compose.NvComposePaintLayer
import io.github.nativeview.compose.NvImmutableBytes
import io.github.nativeview.compose.NvResourceLookup
import io.github.nativeview.host.Key64
import io.github.nativeview.host.SceneReader
import io.github.nativeview.host.TableReader
import io.github.nativeview.modules.canvas.DrawList
import io.github.nativeview.modules.canvas.generated.NvCanvasTables

/** Compose-immutable snapshot of an `nv.canvas` node captured during `NvSceneCapture`. */
@Immutable
data class NvCanvasSnapshot(
    val drawList: NvImmutableBytes?,
    override val resourceId: Int,
) : NvComponentSnapshot

/** Pluggable Jetpack Compose [NvComposePaintComponent] for `nv.canvas`. */
class NvCanvasComposeComponent : NvComposePaintComponent {
    override val tableKey: Key64 = NvCanvasTables.Canvas.KEY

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
        if (row < 0) return NvCanvasSnapshot(drawList = null, resourceId = 0)
        val resId = NvCanvasTables.Canvas.Row.decode(table, row).drawList
        val prevCanvas = prev as? NvCanvasSnapshot
        val drawList = if (prevCanvas?.drawList != null && prevCanvas.resourceId == resId && reusable(resId)) {
            prevCanvas.drawList
        } else if (resId == 0) {
            null
        } else {
            val res = resources.resource(resId)
            if (res == null || res.kind != DrawList.KIND) {
                null
            } else {
                val bytes = ByteArray(res.bytes.remaining())
                res.bytes.duplicate().get(bytes)
                NvImmutableBytes(bytes)
            }
        }
        return NvCanvasSnapshot(drawList = drawList, resourceId = resId)
    }

    override fun createPainter(): NvComposeComponentPainter = object : NvComposeComponentPainter {
        private val painter = NvDrawListPainter()

        override fun draw(scope: DrawScope, snapshot: NvComponentSnapshot) {
            val canvas = snapshot as? NvCanvasSnapshot ?: return
            val bytes = canvas.drawList?.bytes ?: return
            painter.draw(scope, bytes)
        }
    }
}
