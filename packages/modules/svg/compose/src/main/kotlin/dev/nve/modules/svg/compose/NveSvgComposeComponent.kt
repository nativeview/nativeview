package dev.nve.modules.svg.compose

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
import dev.nve.modules.svg.SvgPicture
import dev.nve.modules.svg.generated.NveSvgTables

/** Compose-immutable snapshot of an `nve.svg` node captured during `NveSceneCapture`. */
@Immutable
data class NveSvgSnapshot(
    val picture: NveImmutableBytes?,
    val tint: Int?,
    override val resourceId: Int,
) : NveComponentSnapshot

/** Pluggable Jetpack Compose [NveComposePaintComponent] for `nve.svg`. */
class NveSvgComposeComponent : NveComposePaintComponent {
    override val tableKey: Key64 = NveSvgTables.Svg.KEY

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
        if (row < 0) return NveSvgSnapshot(picture = null, tint = null, resourceId = 0)
        val resId = table.u32(row, NveSvgTables.Svg.PICTURE)
        val tint = if (table.isPresent(row, NveSvgTables.Svg.TINT)) table.color(row, NveSvgTables.Svg.TINT) else null
        val prevSvg = prev as? NveSvgSnapshot
        val picture = if (prevSvg?.picture != null && prevSvg.resourceId == resId && reusable(resId)) {
            prevSvg.picture
        } else if (resId == 0) {
            null
        } else {
            val res = resources.resource(resId)
            if (res == null || res.kind != SvgPicture.KIND) {
                null
            } else {
                val bytes = ByteArray(res.bytes.remaining())
                res.bytes.duplicate().get(bytes)
                NveImmutableBytes(bytes)
            }
        }
        return NveSvgSnapshot(picture = picture, tint = tint, resourceId = resId)
    }

    override fun createPainter(): NveComposeComponentPainter = object : NveComposeComponentPainter {
        private val painter = NveSvgPainter()

        override fun draw(scope: DrawScope, snapshot: NveComponentSnapshot) {
            val svg = snapshot as? NveSvgSnapshot ?: return
            val bytes = svg.picture?.bytes ?: return
            painter.draw(scope, bytes, svg.tint)
        }
    }
}
