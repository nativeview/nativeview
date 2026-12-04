package dev.nve.modules.charts.compose

import androidx.compose.runtime.Immutable
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.drawIntoCanvas
import androidx.compose.ui.graphics.nativeCanvas
import dev.nve.compose.NveComponentSnapshot
import dev.nve.compose.NveComposeComponentPainter
import dev.nve.compose.NveComposePaintComponent
import dev.nve.compose.NveComposePaintLayer
import dev.nve.compose.NveImmutableBytes
import dev.nve.compose.NveResourceLookup
import dev.nve.host.Key64
import dev.nve.host.SceneReader
import dev.nve.host.TableReader
import dev.nve.modules.charts.ChartModel
import dev.nve.modules.charts.ChartPainter
import dev.nve.modules.charts.generated.NveChartsTables

/** Compose-immutable snapshot of an `nve.chart` node captured during `NveSceneCapture`. */
@Immutable
data class NveChartsSnapshot(
    val specBytes: NveImmutableBytes?,
    val paletteBytes: NveImmutableBytes?,
    override val resourceId: Int,
    val paletteResourceId: Int,
    val title: String,
    val ariaLabel: String,
    val selected: ChartModel.Selection? = null,
) : NveComponentSnapshot {
    override val secondaryResourceId: Int get() = paletteResourceId
}

/**
 * Pluggable Jetpack Compose [NveComposePaintComponent] for `nve.chart` supporting all 7
 * [ChartModel.Kind] visualizations by delegating directly to the shared [ChartPainter].
 */
class NveChartsComposeComponent : NveComposePaintComponent {
    override val tableKey: Key64 = NveChartsTables.Chart.KEY

    override val paintLayer: NveComposePaintLayer = NveComposePaintLayer.BEFORE_BORDERS

    override fun capture(
        scene: SceneReader,
        table: TableReader,
        nodeIndex: Int,
        resources: NveResourceLookup,
        prev: NveComponentSnapshot?,
        reusable: (Int) -> Boolean,
    ): NveComponentSnapshot? {
        val row = scene.rowOf(table, nodeIndex)
        if (row < 0) return null
        val prevChart = prev as? NveChartsSnapshot

        val specId = table.u32(row, NveChartsTables.Chart.SPEC)
        val specBytes = if (prevChart?.specBytes != null && prevChart.resourceId == specId && reusable(specId)) {
            prevChart.specBytes
        } else {
            copyResource(resources, specId, NveChartsTables.Chart.SPEC_RESOURCE_KIND)
        }

        val paletteId = table.u32(row, NveChartsTables.Chart.PALETTE)
        val paletteBytes = if (
            prevChart?.paletteBytes != null &&
            prevChart.paletteResourceId == paletteId &&
            reusable(paletteId)
        ) {
            prevChart.paletteBytes
        } else {
            copyResource(resources, paletteId, NveChartsTables.Chart.PALETTE_RESOURCE_KIND)
        }

        val decodedSelection = ChartModel.decodeSelection(table, row)
        val selected = if (prevChart != null && prevChart.selected == decodedSelection) {
            prevChart.selected
        } else {
            decodedSelection
        }

        return NveChartsSnapshot(
            specBytes = specBytes,
            paletteBytes = paletteBytes,
            resourceId = specId,
            paletteResourceId = paletteId,
            title = scene.text(table, row, NveChartsTables.Chart.TITLE),
            ariaLabel = scene.text(table, row, NveChartsTables.Chart.ARIA_LABEL),
            selected = selected,
        )
    }

    override fun createPainter(): NveComposeComponentPainter = ChartComposePainter()

    internal class ChartComposePainter : NveComposeComponentPainter {
        private val painter = ChartPainter()
        private var lastSpecBytes: NveImmutableBytes? = null
        private var lastPaletteBytes: NveImmutableBytes? = null
        private var lastTitle: String = ""
        private var lastAriaLabel: String = ""
        private var lastSelected: ChartModel.Selection? = null
        private var cachedSpec: ChartModel.Spec? = null
        private var cachedPalette: ChartModel.Palette = ChartModel.Palette.DEFAULT_DARK
        private var cachedModel: ChartModel? = null
        internal var specDecodeCount: Int = 0
            private set
        internal var paletteDecodeCount: Int = 0
            private set

        override fun draw(scope: DrawScope, snapshot: NveComponentSnapshot) {
            val chart = snapshot as? NveChartsSnapshot ?: return
            var modelDirty = false
            if (chart.specBytes != lastSpecBytes) {
                lastSpecBytes = chart.specBytes
                cachedSpec = chart.specBytes?.bytes?.let {
                    specDecodeCount++
                    ChartModel.Spec.decode(it)
                }
                modelDirty = true
            }
            if (chart.paletteBytes != lastPaletteBytes) {
                lastPaletteBytes = chart.paletteBytes
                cachedPalette = chart.paletteBytes?.bytes?.let {
                    paletteDecodeCount++
                    ChartModel.Palette.decode(it)
                } ?: ChartModel.Palette.DEFAULT_DARK
                modelDirty = true
            }
            if (
                modelDirty ||
                chart.title != lastTitle ||
                chart.ariaLabel != lastAriaLabel ||
                chart.selected != lastSelected
            ) {
                lastTitle = chart.title
                lastAriaLabel = chart.ariaLabel
                lastSelected = chart.selected
                val spec = cachedSpec
                cachedModel = if (spec == null) {
                    painter.clear()
                    null
                } else {
                    ChartModel(spec, cachedPalette, chart.title, chart.ariaLabel, chart.selected)
                }
            }
            val model = cachedModel ?: return
            scope.drawIntoCanvas { canvas ->
                painter.draw(
                    canvas.nativeCanvas,
                    model,
                    scope.size.width,
                    scope.size.height,
                    scope.density,
                )
            }
        }
    }

    private companion object {
        fun copyResource(resources: NveResourceLookup, resId: Int, expectedKind: Key64): NveImmutableBytes? {
            if (resId == 0) return null
            val res = resources.resource(resId) ?: return null
            if (res.kind != expectedKind) return null
            val bytes = ByteArray(res.bytes.remaining())
            res.bytes.duplicate().get(bytes)
            return NveImmutableBytes(bytes)
        }
    }
}
