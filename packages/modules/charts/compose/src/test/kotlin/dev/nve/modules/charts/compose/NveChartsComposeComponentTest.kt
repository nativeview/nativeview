package dev.nve.modules.charts.compose

import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Canvas
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.drawscope.CanvasDrawScope
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.graphics.toPixelMap
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.LayoutDirection
import dev.nve.android.TestScene
import dev.nve.compose.NveComposeComponentRegistry
import dev.nve.compose.NveResource
import dev.nve.compose.NveSceneCapture
import dev.nve.compose.NveSceneState
import dev.nve.host.Rgba
import dev.nve.modules.charts.ChartLayout
import dev.nve.modules.charts.ChartModel
import dev.nve.modules.charts.ChartTestFixtures
import dev.nve.modules.charts.generated.NveChartsTables
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import java.nio.ByteBuffer

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class NveChartsComposeComponentTest {
    private fun countPlotPixels(img: ImageBitmap, plot: ChartLayout.Rect, bgArgb: Int, exactArgb: Int = 0): Int {
        val pm = img.toPixelMap()
        val x0 = plot.x.toInt().coerceAtLeast(0)
        val y0 = plot.y.toInt().coerceAtLeast(0)
        val x1 = kotlin.math.ceil(plot.right().toDouble()).toInt().coerceAtMost(img.width)
        val y1 = kotlin.math.ceil(plot.bottom().toDouble()).toInt().coerceAtMost(img.height)
        var count = 0
        for (y in y0 until y1) {
            for (x in x0 until x1) {
                val px = pm[x, y].toArgb()
                if (if (exactArgb != 0) px == exactArgb else px != bgArgb) count++
            }
        }
        return count
    }

    @Test
    fun capturesAndRendersAllSevenChartKindsInvalidatesDirtyPaletteAndPrunesDetach() {
        val comp = NveChartsComposeComponent()
        val registry = NveComposeComponentRegistry().register(comp)
        val state = NveSceneState()
        val kinds = ChartModel.Kind.values()
        val specs = kinds.associateWith { ChartTestFixtures.sampleSpec(it) }
        val decodedSpecs = specs.mapValues { ChartModel.Spec.decode(it.value)!! }

        val bg1 = ChartTestFixtures.packRgba(18, 18, 22, 255)
        val s0 = ChartTestFixtures.packRgba(56, 189, 248, 255)
        val s1 = ChartTestFixtures.packRgba(249, 115, 22, 255)
        var paletteBytes = ChartTestFixtures.palette(bg1, s0, s1)
        val palResId = 99
        var specReads = 0
        var paletteReads = 0

        val lookup = { id: Int ->
            when {
                id == palResId -> {
                    paletteReads++
                    NveResource(NveChartsTables.Chart.PALETTE_RESOURCE_KIND, ByteBuffer.wrap(paletteBytes))
                }
                id - 10 in kinds.indices -> {
                    specReads++
                    NveResource(NveChartsTables.Chart.SPEC_RESOURCE_KIND, ByteBuffer.wrap(specs[kinds[id - 10]]!!))
                }
                else -> null
            }
        }

        fun makeScene(frameId: Long, titleSuffix: String, skipFirst: Boolean = false): TestScene {
            val s = TestScene(capacity = 16, frameId = frameId, epoch = 1)
            val tbl = s.table(NveChartsTables.Chart.KEY, NveChartsTables.Chart.WORDS)
            kinds.forEachIndexed { i, kind ->
                val node = 2 + i
                s.node(node, 1, 0f, i * 100f, 200f, 90f)
                if (!skipFirst || i > 0) {
                    tbl.set(node, NveChartsTables.Chart.SPEC, 10 + i)
                        .set(node, NveChartsTables.Chart.PALETTE, palResId)
                        .set(node, NveChartsTables.Chart.TITLE, kind.name + titleSuffix)
                    s.primary(node, 0)
                }
            }
            return s
        }

        val f1 = makeScene(1L, "")
        NveSceneCapture.capture(f1.reader(), lookup, state, registry)
        assertEquals(kinds.size, specReads)
        assertEquals(kinds.size, paletteReads)

        val painter = comp.createPainter()
        kinds.forEachIndexed { i, kind ->
            val snap = state[f1.id(2 + i)]?.component as? NveChartsSnapshot
            assertNotNull("snapshot present for $kind", snap)
            assertEquals(palResId, snap!!.secondaryResourceId)
            val img = ImageBitmap(200, 90)
            CanvasDrawScope().draw(Density(1f), LayoutDirection.Ltr, Canvas(img), Size(200f, 90f)) {
                painter.draw(this, snap)
            }
            val plot = ChartLayout.computePlotRect(decodedSpecs[kind]!!, 200f, 90f, 1f)
            assertEquals("bg pixel matches palette for $kind", Rgba.toArgb(bg1), img.toPixelMap()[1, 1].toArgb())
            val s0Px = countPlotPixels(img, plot, Rgba.toArgb(bg1), Rgba.toArgb(s0))
            assertTrue("chart $kind painted series0 pixels ($s0Px)", s0Px > 20)
            if (kind == ChartModel.Kind.STACKED_BAR || kind == ChartModel.Kind.TREEMAP) {
                val s1Px = countPlotPixels(img, plot, Rgba.toArgb(bg1), Rgba.toArgb(s1))
                assertTrue("chart $kind painted series1 pixels ($s1Px)", s1Px > 20)
            }
        }

        // Frame 2: only title changes on node 2 -> specBytes AND paletteBytes reused without re-reading.
        val snapBefore = state[f1.id(2)]?.component as NveChartsSnapshot
        val f2 = makeScene(2L, "-v2").also { it.dirty = intArrayOf(2) }
        NveSceneCapture.capture(f2.reader(), lookup, state, registry)
        val snapAfter = state[f2.id(2)]?.component as NveChartsSnapshot
        assertEquals(kinds.size, specReads)
        assertEquals(kinds.size, paletteReads)
        assertSame(snapBefore.specBytes, snapAfter.specBytes)
        assertSame(snapBefore.paletteBytes, snapAfter.paletteBytes)
        assertEquals("BAR-v2", snapAfter.title)

        // Frame 3 (High #1): ONLY dirty_resources=[palResId], zero dirty nodes -> palette re-captured, spec reused!
        val bg2 = ChartTestFixtures.packRgba(248, 250, 252, 255)
        val s0Alt = ChartTestFixtures.packRgba(16, 185, 129, 255)
        paletteBytes = ChartTestFixtures.palette(bg2, s0Alt, s1)
        val f3 = makeScene(3L, "-v2").also {
            it.dirty = intArrayOf()
            it.dirtyResources.add(palResId)
        }
        NveSceneCapture.capture(f3.reader(), lookup, state, registry)
        assertEquals("specBytes never re-read on palette-only dirty", kinds.size, specReads)
        assertEquals("every chart re-read dirty palette", kinds.size * 2, paletteReads)
        val snapPal = state[f3.id(2)]?.component as NveChartsSnapshot
        assertSame(snapAfter.specBytes, snapPal.specBytes)
        assertNotEquals(snapAfter.paletteBytes, snapPal.paletteBytes)

        val imgPal = ImageBitmap(200, 90)
        CanvasDrawScope().draw(Density(1f), LayoutDirection.Ltr, Canvas(imgPal), Size(200f, 90f)) {
            painter.draw(this, snapPal)
        }
        assertEquals(Rgba.toArgb(bg2), imgPal.toPixelMap()[1, 1].toArgb())
        val barPlot = ChartLayout.computePlotRect(decodedSpecs[ChartModel.Kind.BAR]!!, 200f, 90f, 1f)
        assertTrue(countPlotPixels(imgPal, barPlot, Rgba.toArgb(bg2), Rgba.toArgb(s0Alt)) > 20)

        // Frame 4: detach node 2 -> secondary resource index drops node 2; next dirty palette only reloads remaining 6.
        val f4 = makeScene(4L, "-v2", skipFirst = true).also {
            it.dirty = intArrayOf()
            it.table(NveChartsTables.Chart.KEY, NveChartsTables.Chart.WORDS).detachedOwners(it.id(2))
        }
        NveSceneCapture.capture(f4.reader(), lookup, state, registry)
        assertNull(state[f4.id(2)]?.component)

        val readsBefore = paletteReads
        val f5 = makeScene(5L, "-v2", skipFirst = true).also {
            it.dirty = intArrayOf()
            it.dirtyResources.add(palResId)
        }
        NveSceneCapture.capture(f5.reader(), lookup, state, registry)
        assertEquals(kinds.size - 1, paletteReads - readsBefore)
    }
}
