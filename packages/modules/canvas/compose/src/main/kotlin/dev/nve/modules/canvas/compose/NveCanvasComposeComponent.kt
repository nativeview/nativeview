package dev.nve.modules.canvas.compose

import androidx.compose.runtime.Immutable
import androidx.compose.ui.graphics.drawscope.DrawScope
import dev.nve.compose.NveComponentSnapshot
import dev.nve.compose.NveComposeComponentPainter
import dev.nve.compose.NveComposePaintComponent
import dev.nve.compose.NveComposePaintLayer
import dev.nve.compose.NveImmutableBytes
import dev.nve.compose.NveResourceLookup
import dev.nve.host.Key64
import dev.nve.host.SceneReader
import dev.nve.host.TableReader
import dev.nve.modules.canvas.DrawList
import dev.nve.modules.canvas.generated.NveCanvasTables

/** Compose-immutable snapshot of an `nve.canvas` node captured during `NveSceneCapture`. */
@Immutable
data class NveCanvasSnapshot(
    val drawList: NveImmutableBytes?,
    override val resourceId: Int,
) : NveComponentSnapshot

/** Pluggable Jetpack Compose [NveComposePaintComponent] for `nve.canvas`. */
class NveCanvasComposeComponent : NveComposePaintComponent {
    override val tableKey: Key64 = NveCanvasTables.Canvas.KEY

    override val paintLayer: NveComposePaintLayer = NveComposePaintLayer.BEFORE_BORDERS

    override fun capture(
        scene: SceneReader,
        table: TableReader,
        nodeIndex: Int,
        resources: NveResourceLookup,
        prev: NveComponentSnapshot?,
        reusable: (Int) -> Boolean,
    ): NveComponentSnapshot {
        val row = scene.rowOf(table, nodeIndex)
        if (row < 0) return NveCanvasSnapshot(drawList = null, resourceId = 0)
        val resId = table.u32(row, NveCanvasTables.Canvas.DRAW_LIST)
        val prevCanvas = prev as? NveCanvasSnapshot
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
                NveImmutableBytes(bytes)
            }
        }
        return NveCanvasSnapshot(drawList = drawList, resourceId = resId)
    }

    override fun createPainter(): NveComposeComponentPainter = object : NveComposeComponentPainter {
        private val painter = NveDrawListPainter()

        override fun draw(scope: DrawScope, snapshot: NveComponentSnapshot) {
            val canvas = snapshot as? NveCanvasSnapshot ?: return
            val bytes = canvas.drawList?.bytes ?: return
            painter.draw(scope, bytes)
        }
    }
}
