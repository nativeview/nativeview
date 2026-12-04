package io.github.nativeview.modules.svg.compose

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
import io.github.nativeview.modules.svg.SvgPicture
import io.github.nativeview.modules.svg.generated.NvSvgTables

/** Compose-immutable snapshot of an `nv.svg` node captured during `NvSceneCapture`. */
@Immutable
data class NvSvgSnapshot(
    val picture: NvImmutableBytes?,
    val tint: Int?,
    override val resourceId: Int,
) : NvComponentSnapshot

/** Pluggable Jetpack Compose [NvComposePaintComponent] for `nv.svg`. */
class NvSvgComposeComponent : NvComposePaintComponent {
    override val tableKey: Key64 = NvSvgTables.Svg.KEY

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
        if (row < 0) return NvSvgSnapshot(picture = null, tint = null, resourceId = 0)
        val resId = table.u32(row, NvSvgTables.Svg.PICTURE)
        val tint = if (table.isPresent(row, NvSvgTables.Svg.TINT)) table.color(row, NvSvgTables.Svg.TINT) else null
        val prevSvg = prev as? NvSvgSnapshot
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
                NvImmutableBytes(bytes)
            }
        }
        return NvSvgSnapshot(picture = picture, tint = tint, resourceId = resId)
    }

    override fun createPainter(): NvComposeComponentPainter = object : NvComposeComponentPainter {
        private val painter = NvSvgPainter()

        override fun draw(scope: DrawScope, snapshot: NvComponentSnapshot) {
            val svg = snapshot as? NvSvgSnapshot ?: return
            val bytes = svg.picture?.bytes ?: return
            painter.draw(scope, bytes, svg.tint)
        }
    }
}
