package dev.nve.modules.progress.compose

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
import dev.nve.host.TableReader
import dev.nve.modules.progress.ProgressCanvasPainter
import dev.nve.modules.progress.ProgressModel
import dev.nve.modules.progress.generated.NveProgressTables

/** Compose-immutable snapshot of an `nve.progress` node captured during `NveSceneCapture`. */
@Immutable
data class NveProgressSnapshot(
    val value: Float,
    val total: Float,
    val indeterminate: Boolean,
    val countsDown: Boolean,
    val timerStartS: Long,
    val timerEndS: Long,
    val hasTint: Boolean,
    val tintRgba: Int,
    val inheritedColorRgba: Int,
) : NveComponentSnapshot

/** Pluggable Jetpack Compose [NveComposePaintComponent] for `nve.progress`. */
class NveProgressComposeComponent(
    private val nowEpochSeconds: () -> Long = { Math.floorDiv(System.currentTimeMillis(), 1000L) },
) : NveComposePaintComponent {
    override val tableKey: Key64 = NveProgressTables.Progress.KEY

    override val paintLayer: NveComposePaintLayer = NveComposePaintLayer.BEFORE_BORDERS

    override fun capture(
        scene: SceneReader,
        table: TableReader,
        nodeIndex: Int,
        resources: NveResourceLookup,
        prev: NveComponentSnapshot?,
        reusable: (Int) -> Boolean,
    ): NveComponentSnapshot? {
        val model = ProgressModel.decode(scene, table, nodeIndex) ?: return null
        val inheritedColor = ProgressCanvasPainter.resolveInheritedColor(scene, nodeIndex)
        return NveProgressSnapshot(
            value = model.value(),
            total = model.total(),
            indeterminate = model.isIndeterminate(),
            countsDown = model.countsDown(),
            timerStartS = model.timerStartS(),
            timerEndS = model.timerEndS(),
            hasTint = model.hasTint(),
            tintRgba = model.tintRgba(),
            inheritedColorRgba = inheritedColor,
        )
    }

    override fun createPainter(): NveComposeComponentPainter = object : NveComposeComponentPainter {
        private val painter = ProgressCanvasPainter()

        override fun draw(scope: DrawScope, snapshot: NveComponentSnapshot) {
            val progress = snapshot as? NveProgressSnapshot ?: return
            val frac = ProgressModel.computeFraction(
                progress.value,
                progress.total,
                progress.indeterminate,
                progress.countsDown,
                progress.timerStartS,
                progress.timerEndS,
                nowEpochSeconds(),
            )
            scope.drawIntoCanvas { canvas ->
                painter.draw(
                    canvas.nativeCanvas,
                    scope.size.width,
                    scope.size.height,
                    scope.density,
                    frac,
                    progress.hasTint,
                    progress.tintRgba,
                    progress.inheritedColorRgba,
                )
            }
        }
    }

    companion object {
        /** Creates a component pinned to [epochSeconds] for deterministic rendering and tests. */
        fun fixedNow(epochSeconds: Long): NveProgressComposeComponent =
            NveProgressComposeComponent { epochSeconds }
    }
}
