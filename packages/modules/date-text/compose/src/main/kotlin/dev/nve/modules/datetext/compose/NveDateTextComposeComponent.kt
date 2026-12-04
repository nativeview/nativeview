package dev.nve.modules.datetext.compose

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
import dev.nve.modules.datetext.DateTextCanvasPainter
import dev.nve.modules.datetext.DateTextModel
import dev.nve.modules.datetext.generated.NveDateTextTables

/** Compose-immutable snapshot of an `nve.date_text` node captured during `NveSceneCapture`. */
@Immutable
data class NveDateTextSnapshot(
    val startEpochS: Long,
    val targetEpochS: Long,
    val mode: DateTextModel.Mode,
    val fallback: String,
    val colorRgba: Int,
    val fontSizeDp: Float,
    val fontWeight: Int,
    val italic: Boolean,
    val textAlign: Int,
) : NveComponentSnapshot

/** Pluggable Jetpack Compose [NveComposePaintComponent] for `nve.date_text`. */
class NveDateTextComposeComponent(
    private val nowEpochSeconds: () -> Long = { Math.floorDiv(System.currentTimeMillis(), 1000L) },
) : NveComposePaintComponent {
    override val tableKey: Key64 = NveDateTextTables.DateText.KEY

    override val paintLayer: NveComposePaintLayer = NveComposePaintLayer.BEFORE_BORDERS

    override fun capture(
        scene: SceneReader,
        table: TableReader,
        nodeIndex: Int,
        resources: NveResourceLookup,
        prev: NveComponentSnapshot?,
        reusable: (Int) -> Boolean,
    ): NveComponentSnapshot? {
        val model = DateTextModel.decode(scene, table, nodeIndex) ?: return null
        val typo = DateTextCanvasPainter.resolveTypography(scene, nodeIndex)
        return NveDateTextSnapshot(
            startEpochS = model.startEpochS(),
            targetEpochS = model.targetEpochS(),
            mode = model.mode(),
            fallback = model.fallback(),
            colorRgba = typo.colorRgba,
            fontSizeDp = typo.fontSizeDp,
            fontWeight = typo.fontWeight,
            italic = typo.italic,
            textAlign = typo.textAlign,
        )
    }

    override fun createPainter(): NveComposeComponentPainter = object : NveComposeComponentPainter {
        private val painter = DateTextCanvasPainter()

        override fun draw(scope: DrawScope, snapshot: NveComponentSnapshot) {
            val dt = snapshot as? NveDateTextSnapshot ?: return
            scope.drawIntoCanvas { canvas ->
                painter.draw(
                    canvas.nativeCanvas,
                    scope.size.width,
                    scope.size.height,
                    scope.density,
                    dt.startEpochS,
                    dt.targetEpochS,
                    dt.mode,
                    dt.fallback,
                    nowEpochSeconds(),
                    dt.colorRgba,
                    dt.fontSizeDp,
                    dt.fontWeight,
                    dt.italic,
                    dt.textAlign,
                )
            }
        }
    }

    companion object {
        /** Creates a component pinned to [epochSeconds] for deterministic rendering and tests. */
        fun fixedNow(epochSeconds: Long): NveDateTextComposeComponent =
            NveDateTextComposeComponent { epochSeconds }
    }
}
