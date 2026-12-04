package dev.nve.modules.toggle.compose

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
import dev.nve.host.generated.NveTables
import dev.nve.modules.toggle.ToggleCanvasPainter
import dev.nve.modules.toggle.ToggleModel
import dev.nve.modules.toggle.generated.NveToggleTables

/** Compose-immutable snapshot of an `nve.toggle` node captured during `NveSceneCapture`. */
@Immutable
data class NveToggleSnapshot(
    val checked: Boolean,
    val disabled: Boolean,
    val hasTint: Boolean,
    val tintRgba: Int,
    val hasVisualChildren: Boolean,
) : NveComponentSnapshot

/** Pluggable Jetpack Compose [NveComposePaintComponent] for `nve.toggle`. */
class NveToggleComposeComponent : NveComposePaintComponent {
    override val tableKey: Key64 = NveToggleTables.Toggle.KEY

    override val paintLayer: NveComposePaintLayer = NveComposePaintLayer.BEFORE_BORDERS

    override val watchesChildren: Boolean = true

    override fun capture(
        scene: SceneReader,
        table: TableReader,
        nodeIndex: Int,
        resources: NveResourceLookup,
        prev: NveComponentSnapshot?,
        reusable: (Int) -> Boolean,
    ): NveComponentSnapshot? {
        val model = ToggleModel.decode(scene, table, nodeIndex) ?: return null
        val hasVisual = ToggleCanvasPainter.hasVisualChildren(
            scene,
            nodeIndex,
            scene.findTable(NveTables.Layout.KEY),
            scene.findTable(NveTables.TextInput.KEY),
        )
        return NveToggleSnapshot(
            checked = model.checked(),
            disabled = model.disabled(),
            hasTint = model.hasTint(),
            tintRgba = model.tintRgba(),
            hasVisualChildren = hasVisual,
        )
    }

    override fun createPainter(): NveComposeComponentPainter = object : NveComposeComponentPainter {
        private val painter = ToggleCanvasPainter()

        override fun draw(scope: DrawScope, snapshot: NveComponentSnapshot) {
            val toggle = snapshot as? NveToggleSnapshot ?: return
            if (toggle.hasVisualChildren) return
            scope.drawIntoCanvas { canvas ->
                painter.draw(
                    canvas.nativeCanvas,
                    scope.size.width,
                    scope.size.height,
                    scope.density,
                    toggle.checked,
                    toggle.disabled,
                    toggle.hasTint,
                    toggle.tintRgba,
                )
            }
        }
    }
}
