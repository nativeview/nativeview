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
import io.github.nativeview.host.SceneSemantics
import io.github.nativeview.host.TableReader
import io.github.nativeview.host.generated.NvRuntimeAbi
import io.github.nativeview.host.generated.NvTables
import io.github.nativeview.modules.svg.SvgPicture
import io.github.nativeview.modules.svg.generated.NvSvgPicture
import io.github.nativeview.modules.svg.generated.NvSvgTables

/** Compose-immutable snapshot of an `nv.svg` node captured during `NvSceneCapture`. */
@Immutable
data class NvSvgSnapshot(
    val picture: NvImmutableBytes?,
    val tint: Int?,
    override val resourceId: Int,
    val hasCurrentColor: Boolean = false,
    val mirror: Boolean = false,
) : NvComponentSnapshot

/** Pluggable Jetpack Compose [NvComposePaintComponent] for `nv.svg`. */
class NvSvgComposeComponent : NvComposePaintComponent {
    override val tableKey: Key64 = NvSvgTables.Svg.KEY

    override val paintLayer: NvComposePaintLayer = NvComposePaintLayer.BEFORE_BORDERS

    override val watchesTypography: Boolean = true

    override fun capture(
        scene: SceneReader,
        table: TableReader,
        nodeIndex: Int,
        resources: NvResourceLookup,
        prev: NvComponentSnapshot?,
        reusable: (Int) -> Boolean,
    ): NvComponentSnapshot {
        val row = scene.rowOf(table, nodeIndex)
        if (row < 0) return NvSvgSnapshot(picture = null, tint = null, resourceId = 0, hasCurrentColor = false)
        val resId = table.u32(row, NvSvgTables.Svg.PICTURE)
        val prevSvg = prev as? NvSvgSnapshot
        val picture: NvImmutableBytes?
        val hasCurrentColor: Boolean
        if (prevSvg?.picture != null && prevSvg.resourceId == resId && reusable(resId)) {
            picture = prevSvg.picture
            hasCurrentColor = prevSvg.hasCurrentColor
        } else if (resId == 0) {
            picture = null
            hasCurrentColor = false
        } else {
            val res = resources.resource(resId)
            if (res == null || res.kind != SvgPicture.KIND) {
                picture = null
                hasCurrentColor = false
            } else {
                val bytes = ByteArray(res.bytes.remaining())
                res.bytes.duplicate().get(bytes)
                val seen = IntArray(1)
                val err = NvSvgPicture.validate(bytes, seen)
                picture = NvImmutableBytes(bytes)
                hasCurrentColor = err == null &&
                    (seen[0] and (NvSvgPicture.PAINT_FILL_CURRENT_COLOR or NvSvgPicture.PAINT_STROKE_CURRENT_COLOR)) != 0
            }
        }
        val tint = if (!hasCurrentColor) {
            null
        } else if (table.isPresent(row, NvSvgTables.Svg.TINT)) {
            table.color(row, NvSvgTables.Svg.TINT)
        } else {
            SceneSemantics.resolveInheritedColor(scene, scene.findTable(NvTables.Typography.KEY), nodeIndex)
        }
        val mirror = table.bool(row, NvSvgTables.Svg.MIRROR_DIRECTIONAL) &&
            scene.facts().layoutDirectionAt(nodeIndex) == NvRuntimeAbi.LAYOUT_DIR_RTL
        return NvSvgSnapshot(
            picture = picture,
            tint = tint,
            resourceId = resId,
            hasCurrentColor = hasCurrentColor,
            mirror = mirror,
        )
    }

    override fun createPainter(): NvComposeComponentPainter = object : NvComposeComponentPainter {
        private val painter = NvSvgPainter()

        override fun draw(scope: DrawScope, snapshot: NvComponentSnapshot) {
            val svg = snapshot as? NvSvgSnapshot ?: return
            val bytes = svg.picture?.bytes ?: return
            painter.draw(scope, bytes, svg.tint, svg.mirror)
        }
    }
}
