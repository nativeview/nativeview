package io.github.nativeview.modules.gauge.compose

import androidx.compose.runtime.Immutable
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.drawIntoCanvas
import androidx.compose.ui.graphics.nativeCanvas
import io.github.nativeview.compose.NvComponentSnapshot
import io.github.nativeview.compose.NvComposeComponentPainter
import io.github.nativeview.compose.NvComposePaintComponent
import io.github.nativeview.compose.NvComposePaintLayer
import io.github.nativeview.compose.NvResourceLookup
import io.github.nativeview.host.Key64
import io.github.nativeview.host.SceneReader
import io.github.nativeview.host.SceneSemantics
import io.github.nativeview.host.TableReader
import io.github.nativeview.host.generated.NvTables
import io.github.nativeview.modules.gauge.GaugeCanvasPainter
import io.github.nativeview.modules.gauge.GaugeModel
import io.github.nativeview.modules.gauge.generated.NvGaugeTables

/** Compose-immutable snapshot of an `nv.gauge` node captured during `NvSceneCapture`. */
@Immutable
data class NvGaugeSnapshot(
    val fraction: Float,
    val circular: Boolean,
    val valueText: String,
    val hasTint: Boolean,
    val tintRgba: Int,
    val inheritedColorRgba: Int,
) : NvComponentSnapshot

/** Pluggable Jetpack Compose [NvComposePaintComponent] for `nv.gauge`. */
class NvGaugeComposeComponent : NvComposePaintComponent {
    override val tableKey: Key64 = NvGaugeTables.Gauge.KEY

    override val paintLayer: NvComposePaintLayer = NvComposePaintLayer.BEFORE_BORDERS

    override val watchesTypography: Boolean = true

    override fun capture(
        scene: SceneReader,
        table: TableReader,
        nodeIndex: Int,
        resources: NvResourceLookup,
        prev: NvComponentSnapshot?,
        reusable: (Int) -> Boolean,
    ): NvComponentSnapshot? {
        val model = GaugeModel.decode(scene, table, nodeIndex) ?: return null
        val inheritedColor = SceneSemantics.resolveInheritedColor(
            scene,
            scene.findTable(NvTables.Typography.KEY),
            nodeIndex,
        )
        return NvGaugeSnapshot(
            fraction = model.normalizedFraction(),
            circular = model.style().isCircular(),
            valueText = model.valueText(),
            hasTint = model.hasTint(),
            tintRgba = model.tintRgba(),
            inheritedColorRgba = inheritedColor,
        )
    }

    override fun createPainter(): NvComposeComponentPainter = object : NvComposeComponentPainter {
        private val painter = GaugeCanvasPainter()

        override fun draw(scope: DrawScope, snapshot: NvComponentSnapshot) {
            val gauge = snapshot as? NvGaugeSnapshot ?: return
            scope.drawIntoCanvas { canvas ->
                painter.draw(
                    canvas.nativeCanvas,
                    scope.size.width,
                    scope.size.height,
                    scope.density,
                    gauge.fraction,
                    gauge.circular,
                    gauge.valueText,
                    gauge.hasTint,
                    gauge.tintRgba,
                    gauge.inheritedColorRgba,
                )
            }
        }
    }
}
