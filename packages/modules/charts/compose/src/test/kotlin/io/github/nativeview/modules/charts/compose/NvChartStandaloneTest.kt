package io.github.nativeview.modules.charts.compose

import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Canvas
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asAndroidBitmap
import androidx.compose.ui.graphics.drawscope.CanvasDrawScope
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.LayoutDirection
import io.github.nativeview.modules.charts.ChartLayout
import io.github.nativeview.modules.charts.ChartModel
import io.github.nativeview.modules.charts.ChartPainter
import io.github.nativeview.modules.charts.ChartTestFixtures
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class NvChartStandaloneTest {
    @Test
    fun drawNvChartMatchesCanonicalParityWithoutSceneState() {
        val painter = ChartPainter()
        val palette = ChartModel.Palette.decode(ChartTestFixtures.canonicalDarkPaletteBytes())!!
        val cases = listOf(
            "stacked_bar" to ChartTestFixtures.canonicalStackedBarSpec(),
            "area" to ChartTestFixtures.canonicalAreaSpec(),
            "heatmap" to ChartTestFixtures.canonicalHeatmapSpec(),
        )
        for ((name, bytes) in cases) {
            val spec = ChartModel.Spec.decode(bytes)
            assertNotNull(spec)
            val model = ChartModel(spec!!, palette, "", "")
            val img = ImageBitmap(ChartTestFixtures.PARITY_WIDTH, ChartTestFixtures.PARITY_HEIGHT)
            CanvasDrawScope().draw(
                Density(1f),
                LayoutDirection.Ltr,
                Canvas(img),
                Size(ChartTestFixtures.PARITY_WIDTH.toFloat(), ChartTestFixtures.PARITY_HEIGHT.toFloat()),
            ) {
                drawNvChart(this, painter, model)
            }
            ChartTestFixtures.verifyCanonicalChartParity(name, img.asAndroidBitmap())
        }
    }

    @Test
    fun resolveNvChartTapHitsHeatmapCellsAndIgnoresNonInteractiveKinds() {
        val hmSpec = ChartModel.Spec.decode(ChartTestFixtures.sampleSpec(ChartModel.Kind.HEATMAP))!!
        val hmModel = ChartModel(hmSpec, ChartModel.Palette.DEFAULT_DARK, "Matrix", "")
        assertEquals("Matrix", resolvedChartDescription(hmModel))

        val plot = ChartLayout.computePlotRect(hmSpec, 200f, 120f, 1f)
        val hit = resolveNvChartTap(hmModel, 200f, 120f, plot.x + 12f, plot.y + 12f, 1f)
        assertEquals(ChartModel.Selection(0, 0), hit)
        assertNull(resolveNvChartTap(hmModel, 200f, 120f, -5f, -5f, 1f))

        val barSpec = ChartModel.Spec.decode(ChartTestFixtures.sampleSpec(ChartModel.Kind.BAR))!!
        val barModel = ChartModel(barSpec, ChartModel.Palette.DEFAULT_DARK, "", "Bar chart label")
        assertEquals("Bar chart label", resolvedChartDescription(barModel))
        assertEquals(ChartModel.Selection(0, 1), resolveNvChartTap(barModel, 200f, 120f, 118f, 60f, 1f))
        assertNull(resolveNvChartTap(barModel, 200f, 120f, -5f, -5f, 1f))
    }
}
