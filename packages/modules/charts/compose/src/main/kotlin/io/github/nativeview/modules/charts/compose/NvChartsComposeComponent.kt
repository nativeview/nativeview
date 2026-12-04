package io.github.nativeview.modules.charts.compose

import androidx.compose.runtime.Immutable
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.drawIntoCanvas
import androidx.compose.ui.graphics.nativeCanvas
import io.github.nativeview.compose.NvComponentSnapshot
import io.github.nativeview.compose.NvComposeComponentPainter
import io.github.nativeview.compose.NvComposePaintComponent
import io.github.nativeview.compose.NvComposePaintLayer
import io.github.nativeview.compose.NvImmutableBytes
import io.github.nativeview.compose.NvResourceLookup
import io.github.nativeview.host.Key64
import io.github.nativeview.host.SceneReader
import io.github.nativeview.host.TableReader
import io.github.nativeview.modules.charts.ChartModel
import io.github.nativeview.modules.charts.ChartPainter
import io.github.nativeview.modules.charts.generated.NvChartsTables

/** Compose-immutable snapshot of an `nv.chart` node captured during `NvSceneCapture`. */
@Immutable
data class NvChartsSnapshot(
    val specBytes: NvImmutableBytes?,
    val paletteBytes: NvImmutableBytes?,
    override val resourceId: Int,
    val paletteResourceId: Int,
    val title: String,
    val ariaLabel: String,
    val selected: ChartModel.Selection? = null,
) : NvComponentSnapshot {
    override val secondaryResourceId: Int get() = paletteResourceId
}

/**
 * Pluggable Jetpack Compose [NvComposePaintComponent] for `nv.chart` supporting all 7
 * [ChartModel.Kind] visualizations by delegating directly to the shared [ChartPainter].
 */
class NvChartsComposeComponent : NvComposePaintComponent {
    override val tableKey: Key64 = NvChartsTables.Chart.KEY

    override val paintLayer: NvComposePaintLayer = NvComposePaintLayer.BEFORE_BORDERS

    override fun capture(
        scene: SceneReader,
        table: TableReader,
        nodeIndex: Int,
        resources: NvResourceLookup,
        prev: NvComponentSnapshot?,
        reusable: (Int) -> Boolean,
    ): NvComponentSnapshot? {
        val row = scene.rowOf(table, nodeIndex)
        if (row < 0) return null
        val prevChart = prev as? NvChartsSnapshot

        val specId = table.u32(row, NvChartsTables.Chart.SPEC)
        val specBytes = if (prevChart?.specBytes != null && prevChart.resourceId == specId && reusable(specId)) {
            prevChart.specBytes
        } else {
            copyResource(resources, specId, NvChartsTables.Chart.SPEC_RESOURCE_KIND)
        }

        val paletteId = table.u32(row, NvChartsTables.Chart.PALETTE)
        val paletteBytes = if (
            prevChart?.paletteBytes != null &&
            prevChart.paletteResourceId == paletteId &&
            reusable(paletteId)
        ) {
            prevChart.paletteBytes
        } else {
            copyResource(resources, paletteId, NvChartsTables.Chart.PALETTE_RESOURCE_KIND)
        }

        val decodedSelection = ChartModel.decodeSelection(table, row)
        val selected = if (prevChart != null && prevChart.selected == decodedSelection) {
            prevChart.selected
        } else {
            decodedSelection
        }

        return NvChartsSnapshot(
            specBytes = specBytes,
            paletteBytes = paletteBytes,
            resourceId = specId,
            paletteResourceId = paletteId,
            title = scene.text(table, row, NvChartsTables.Chart.TITLE),
            ariaLabel = scene.text(table, row, NvChartsTables.Chart.ARIA_LABEL),
            selected = selected,
        )
    }

    override fun createPainter(): NvComposeComponentPainter = ChartComposePainter()

    internal class ChartComposePainter : NvComposeComponentPainter {
        private val painter = ChartPainter()
        private var lastSpecBytes: NvImmutableBytes? = null
        private var lastPaletteBytes: NvImmutableBytes? = null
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

        override fun draw(scope: DrawScope, snapshot: NvComponentSnapshot) {
            val chart = snapshot as? NvChartsSnapshot ?: return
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
        fun copyResource(resources: NvResourceLookup, resId: Int, expectedKind: Key64): NvImmutableBytes? {
            if (resId == 0) return null
            val res = resources.resource(resId) ?: return null
            if (res.kind != expectedKind) return null
            val bytes = ByteArray(res.bytes.remaining())
            res.bytes.duplicate().get(bytes)
            return NvImmutableBytes(bytes)
        }
    }
}
