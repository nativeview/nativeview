package dev.nve.modules.gauge.compose

import androidx.compose.runtime.Immutable
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.drawIntoCanvas
import androidx.compose.ui.graphics.nativeCanvas
import dev.nve.compose.NveComponentSnapshot
import dev.nve.compose.NveComposeComponentPainter
import dev.nve.compose.NveComposePaintComponent
import dev.nve.compose.NveComposePaintLayer
import dev.nve.compose.NveResourceLookup
import dev.nve.host.Key64
import dev.nve.host.SceneReader
import dev.nve.host.SceneSemantics
import dev.nve.host.TableReader
import dev.nve.host.generated.NveTables
import dev.nve.modules.gauge.GaugeCanvasPainter
import dev.nve.modules.gauge.GaugeModel
import dev.nve.modules.gauge.generated.NveGaugeTables

/** Compose-immutable snapshot of an `nve.gauge` node captured during `NveSceneCapture`. */
@Immutable
data class NveGaugeSnapshot(
    val fraction: Float,
    val circular: Boolean,
    val valueText: String,
    val hasTint: Boolean,
    val tintRgba: Int,
    val inheritedColorRgba: Int,
) : NveComponentSnapshot

/** Pluggable Jetpack Compose [NveComposePaintComponent] for `nve.gauge`. */
class NveGaugeComposeComponent : NveComposePaintComponent {
    override val tableKey: Key64 = NveGaugeTables.Gauge.KEY

    override val paintLayer: NveComposePaintLayer = NveComposePaintLayer.BEFORE_BORDERS

    override val watchesTypography: Boolean = true

    override fun capture(
        scene: SceneReader,
        table: TableReader,
        nodeIndex: Int,
        resources: NveResourceLookup,
        prev: NveComponentSnapshot?,
        reusable: (Int) -> Boolean,
    ): NveComponentSnapshot? {
        val model = GaugeModel.decode(scene, table, nodeIndex) ?: return null
        val inheritedColor = SceneSemantics.resolveInheritedColor(
            scene,
            scene.findTable(NveTables.Typography.KEY),
            nodeIndex,
        )
        return NveGaugeSnapshot(
            fraction = model.normalizedFraction(),
            circular = model.style().isCircular(),
            valueText = model.valueText(),
            hasTint = model.hasTint(),
            tintRgba = model.tintRgba(),
            inheritedColorRgba = inheritedColor,
        )
    }

    override fun createPainter(): NveComposeComponentPainter = object : NveComposeComponentPainter {
        private val painter = GaugeCanvasPainter()

        override fun draw(scope: DrawScope, snapshot: NveComponentSnapshot) {
            val gauge = snapshot as? NveGaugeSnapshot ?: return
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
