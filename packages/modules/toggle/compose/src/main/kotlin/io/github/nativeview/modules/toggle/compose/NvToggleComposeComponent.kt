package io.github.nativeview.modules.toggle.compose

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
import io.github.nativeview.host.TableReader
import io.github.nativeview.host.generated.NvTables
import io.github.nativeview.modules.toggle.ToggleCanvasPainter
import io.github.nativeview.modules.toggle.ToggleModel
import io.github.nativeview.modules.toggle.generated.NvToggleTables

/** Compose-immutable snapshot of an `nv.toggle` node captured during `NvSceneCapture`. */
@Immutable
data class NvToggleSnapshot(
    val checked: Boolean,
    val disabled: Boolean,
    val hasTint: Boolean,
    val tintRgba: Int,
    val hasVisualChildren: Boolean,
) : NvComponentSnapshot

/** Pluggable Jetpack Compose [NvComposePaintComponent] for `nv.toggle`. */
class NvToggleComposeComponent : NvComposePaintComponent {
    override val tableKey: Key64 = NvToggleTables.Toggle.KEY

    override val paintLayer: NvComposePaintLayer = NvComposePaintLayer.BEFORE_BORDERS

    override val watchesChildren: Boolean = true

    override fun capture(
        scene: SceneReader,
        table: TableReader,
        nodeIndex: Int,
        resources: NvResourceLookup,
        prev: NvComponentSnapshot?,
        reusable: (Int) -> Boolean,
    ): NvComponentSnapshot? {
        val model = ToggleModel.decode(scene, table, nodeIndex) ?: return null
        val hasVisual = ToggleCanvasPainter.hasVisualChildren(
            scene,
            nodeIndex,
            scene.findTable(NvTables.Layout.KEY),
        )
        return NvToggleSnapshot(
            checked = model.checked(),
            disabled = model.disabled(),
            hasTint = model.hasTint(),
            tintRgba = model.tintRgba(),
            hasVisualChildren = hasVisual,
        )
    }

    override fun createPainter(): NvComposeComponentPainter = object : NvComposeComponentPainter {
        private val painter = ToggleCanvasPainter()

        override fun draw(scope: DrawScope, snapshot: NvComponentSnapshot) {
            val toggle = snapshot as? NvToggleSnapshot ?: return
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
