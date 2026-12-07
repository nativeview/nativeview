package io.github.nativeview.modules.charts.compose

import android.graphics.Bitmap
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Canvas
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asAndroidBitmap
import androidx.compose.ui.graphics.drawscope.CanvasDrawScope
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.graphics.toPixelMap
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.LayoutDirection
import io.github.nativeview.android.TestScene
import io.github.nativeview.compose.NvComposeComponentRegistry
import io.github.nativeview.compose.NvResource
import io.github.nativeview.compose.NvSceneCapture
import io.github.nativeview.compose.NvSceneState
import io.github.nativeview.host.Rgba
import io.github.nativeview.modules.charts.ChartLayout
import io.github.nativeview.modules.charts.ChartModel
import io.github.nativeview.modules.charts.ChartTestFixtures
import io.github.nativeview.modules.charts.generated.NvChartsTables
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
class NvChartsComposeComponentTest {
    private fun countPlotPixels(
        img: ImageBitmap,
        plot: ChartLayout.Rect,
        bgArgb: Int,
        exactArgb: Int = 0,
        tol: Int = 0,
    ): Int {
        val pm = img.toPixelMap()
        val x0 = plot.x.toInt().coerceAtLeast(0)
        val y0 = plot.y.toInt().coerceAtLeast(0)
        val x1 = kotlin.math.ceil(plot.right().toDouble()).toInt().coerceAtMost(img.width)
        val y1 = kotlin.math.ceil(plot.bottom().toDouble()).toInt().coerceAtMost(img.height)
        var count = 0
        for (y in y0 until y1) {
            for (x in x0 until x1) {
                val px = pm[x, y].toArgb()
                if (if (exactArgb != 0) (if (tol == 0) px == exactArgb else ChartTestFixtures.argbNear(px, exactArgb, tol)) else px != bgArgb) count++
            }
        }
        return count
    }

    @Test
    fun capturesAndRendersAllSevenChartKindsInvalidatesDirtyPaletteAndPrunesDetach() {
        val comp = NvChartsComposeComponent()
        val registry = NvComposeComponentRegistry().register(comp)
        val state = NvSceneState()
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
                    NvResource(NvChartsTables.Chart.PALETTE_RESOURCE_KIND, ByteBuffer.wrap(paletteBytes))
                }
                id - 10 in kinds.indices -> {
                    specReads++
                    NvResource(NvChartsTables.Chart.SPEC_RESOURCE_KIND, ByteBuffer.wrap(specs[kinds[id - 10]]!!))
                }
                else -> null
            }
        }

        fun makeScene(frameId: Long, titleSuffix: String, skipFirst: Boolean = false): TestScene {
            val s = TestScene(capacity = 16, frameId = frameId, epoch = 1)
            val tbl = s.table(NvChartsTables.Chart.KEY, NvChartsTables.Chart.WORDS)
            kinds.forEachIndexed { i, kind ->
                val node = 2 + i
                s.node(node, 1, 0f, i * 100f, 200f, 90f)
                if (!skipFirst || i > 0) {
                    tbl.set(node, NvChartsTables.Chart.SPEC, 10 + i)
                        .set(node, NvChartsTables.Chart.PALETTE, palResId)
                        .set(node, NvChartsTables.Chart.TITLE, kind.name + titleSuffix)
                    s.primary(node, 0)
                }
            }
            return s
        }

        val f1 = makeScene(1L, "")
        NvSceneCapture.capture(f1.reader(), lookup, state, registry)
        assertEquals(kinds.size, specReads)
        assertEquals(kinds.size, paletteReads)

        val painter = comp.createPainter()
        val bg1Argb = Rgba.toArgb(bg1)
        val surfaceArgb = Rgba.toArgb(ChartTestFixtures.DEFAULT_SURFACE_RGBA)
        val s0Argb = Rgba.toArgb(s0)
        val s1Argb = Rgba.toArgb(s1)
        kinds.forEachIndexed { i, kind ->
            val snap = state[f1.id(2 + i)]?.component as? NvChartsSnapshot
            assertNotNull("snapshot present for $kind", snap)
            assertEquals(palResId, snap!!.secondaryResourceId)
            val img = ImageBitmap(200, 90)
            CanvasDrawScope().draw(Density(1f), LayoutDirection.Ltr, Canvas(img), Size(200f, 90f)) {
                painter.draw(this, snap)
            }
            val plot = ChartLayout.computePlotRect(decodedSpecs[kind]!!, 200f, 90f, 1f)
            assertEquals("bg pixel matches palette for $kind", bg1Argb, img.toPixelMap()[10, 1].toArgb())
            val (expectedS0, tol) = when (kind) {
                ChartModel.Kind.TREEMAP -> ChartTestFixtures.blendOver(surfaceArgb, s0Argb, 0.22f) to 2
                ChartModel.Kind.HEATMAP -> ChartTestFixtures.blendOver(bg1Argb, s0Argb, 0.28f) to 2
                else -> s0Argb to 0
            }
            val s0Px = countPlotPixels(img, plot, bg1Argb, expectedS0, tol)
            assertTrue("chart $kind painted series0 pixels ($s0Px)", s0Px > 20)
            if (kind == ChartModel.Kind.STACKED_BAR || kind == ChartModel.Kind.TREEMAP) {
                val expectedS1 = if (kind == ChartModel.Kind.TREEMAP) {
                    ChartTestFixtures.blendOver(surfaceArgb, s1Argb, 0.22f)
                } else {
                    s1Argb
                }
                val s1Px = countPlotPixels(img, plot, bg1Argb, expectedS1, tol)
                assertTrue("chart $kind painted series1 pixels ($s1Px)", s1Px > 20)
            }
        }

        // Frame 2: only title changes on node 2 -> specBytes AND paletteBytes reused without re-reading.
        val snapBefore = state[f1.id(2)]?.component as NvChartsSnapshot
        val f2 = makeScene(2L, "-v2").also { it.dirty = intArrayOf(2) }
        NvSceneCapture.capture(f2.reader(), lookup, state, registry)
        val snapAfter = state[f2.id(2)]?.component as NvChartsSnapshot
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
        NvSceneCapture.capture(f3.reader(), lookup, state, registry)
        assertEquals("specBytes never re-read on palette-only dirty", kinds.size, specReads)
        assertEquals("every chart re-read dirty palette", kinds.size * 2, paletteReads)
        val snapPal = state[f3.id(2)]?.component as NvChartsSnapshot
        assertSame(snapAfter.specBytes, snapPal.specBytes)
        assertNotEquals(snapAfter.paletteBytes, snapPal.paletteBytes)

        val imgPal = ImageBitmap(200, 90)
        CanvasDrawScope().draw(Density(1f), LayoutDirection.Ltr, Canvas(imgPal), Size(200f, 90f)) {
            painter.draw(this, snapPal)
        }
        assertEquals(Rgba.toArgb(bg2), imgPal.toPixelMap()[10, 1].toArgb())
        val barPlot = ChartLayout.computePlotRect(decodedSpecs[ChartModel.Kind.BAR]!!, 200f, 90f, 1f)
        assertTrue(countPlotPixels(imgPal, barPlot, Rgba.toArgb(bg2), Rgba.toArgb(s0Alt)) > 20)

        // Frame 4: detach node 2 -> secondary resource index drops node 2; next dirty palette only reloads remaining 6.
        val f4 = makeScene(4L, "-v2", skipFirst = true).also {
            it.dirty = intArrayOf()
            it.table(NvChartsTables.Chart.KEY, NvChartsTables.Chart.WORDS).detachedOwners(it.id(2))
        }
        NvSceneCapture.capture(f4.reader(), lookup, state, registry)
        assertNull(state[f4.id(2)]?.component)

        val readsBefore = paletteReads
        val f5 = makeScene(5L, "-v2", skipFirst = true).also {
            it.dirty = intArrayOf()
            it.dirtyResources.add(palResId)
        }
        NvSceneCapture.capture(f5.reader(), lookup, state, registry)
        assertEquals(kinds.size - 1, paletteReads - readsBefore)
    }

    @Test
    fun selectionOnlyUpdateRepaintsFocusBorderWithoutRedecodingSpecOrPalette() {
        val comp = NvChartsComposeComponent()
        val registry = NvComposeComponentRegistry().register(comp)
        val state = NvSceneState()

        val bg = ChartTestFixtures.packRgba(18, 18, 22, 255)
        val s0 = ChartTestFixtures.packRgba(56, 189, 248, 255)
        val s1 = ChartTestFixtures.packRgba(249, 115, 22, 255)
        val focus = ChartTestFixtures.packRgba(255, 220, 0, 255)
        val bgArgb = Rgba.toArgb(bg)
        val focusArgb = Rgba.toArgb(focus)

        val tmBytes = ChartTestFixtures.sampleSpec(ChartModel.Kind.TREEMAP)
        val hmBytes = ChartTestFixtures.sampleSpec(ChartModel.Kind.HEATMAP)
        val palBytes = ChartTestFixtures.palette(bg, s0, s1, focus)
        val tmSpec = ChartModel.Spec.decode(tmBytes)!!
        val hmSpec = ChartModel.Spec.decode(hmBytes)!!
        val tmPlot = ChartLayout.computePlotRect(tmSpec, 200f, 100f, 1f)
        val hmPlot = ChartLayout.computePlotRect(hmSpec, 200f, 100f, 1f)

        var specReads = 0
        var paletteReads = 0
        val lookup = { id: Int ->
            when (id) {
                10 -> {
                    specReads++
                    NvResource(NvChartsTables.Chart.SPEC_RESOURCE_KIND, ByteBuffer.wrap(tmBytes))
                }
                11 -> {
                    specReads++
                    NvResource(NvChartsTables.Chart.SPEC_RESOURCE_KIND, ByteBuffer.wrap(hmBytes))
                }
                99 -> {
                    paletteReads++
                    NvResource(NvChartsTables.Chart.PALETTE_RESOURCE_KIND, ByteBuffer.wrap(palBytes))
                }
                else -> null
            }
        }

        fun scene(frameId: Long, tmSel: ChartModel.Selection?, hmSel: ChartModel.Selection?): TestScene {
            val s = TestScene(capacity = 8, frameId = frameId, epoch = 1)
            val tbl = s.table(NvChartsTables.Chart.KEY, NvChartsTables.Chart.WORDS)
            s.node(2, 1, 0f, 0f, 200f, 100f)
            s.node(3, 1, 0f, 110f, 200f, 100f)
            tbl.set(2, NvChartsTables.Chart.SPEC, 10).set(2, NvChartsTables.Chart.PALETTE, 99)
            if (tmSel != null) {
                tbl.set(2, NvChartsTables.Chart.SELECTED_GROUP, tmSel.groupIdx)
                    .set(2, NvChartsTables.Chart.SELECTED_ITEM, tmSel.itemIdx)
            }
            tbl.set(3, NvChartsTables.Chart.SPEC, 11).set(3, NvChartsTables.Chart.PALETTE, 99)
            if (hmSel != null) {
                tbl.set(3, NvChartsTables.Chart.SELECTED_GROUP, hmSel.groupIdx)
                    .set(3, NvChartsTables.Chart.SELECTED_ITEM, hmSel.itemIdx)
            }
            s.primary(2, 0).primary(3, 0)
            return s
        }

        val tmPainter = comp.createPainter() as NvChartsComposeComponent.ChartComposePainter
        val hmPainter = comp.createPainter() as NvChartsComposeComponent.ChartComposePainter

        fun render(painter: NvChartsComposeComponent.ChartComposePainter, snap: NvChartsSnapshot): ImageBitmap {
            val img = ImageBitmap(200, 100)
            CanvasDrawScope().draw(Density(1f), LayoutDirection.Ltr, Canvas(img), Size(200f, 100f)) {
                painter.draw(this, snap)
            }
            return img
        }

        // Frame 1: unselected
        val f1 = scene(1L, null, null)
        NvSceneCapture.capture(f1.reader(), lookup, state, registry)
        val tmSnap1 = state[f1.id(2)]?.component as NvChartsSnapshot
        val hmSnap1 = state[f1.id(3)]?.component as NvChartsSnapshot
        assertNull(tmSnap1.selected)
        assertNull(hmSnap1.selected)
        assertEquals(0, countPlotPixels(render(tmPainter, tmSnap1), tmPlot, bgArgb, focusArgb))
        assertEquals(0, countPlotPixels(render(hmPainter, hmSnap1), hmPlot, bgArgb, focusArgb))
        assertEquals(2, specReads)
        assertEquals(2, paletteReads)
        assertEquals(1, tmPainter.specDecodeCount)
        assertEquals(1, tmPainter.paletteDecodeCount)
        assertEquals(1, hmPainter.specDecodeCount)
        assertEquals(1, hmPainter.paletteDecodeCount)

        // Frame 2: selection-only change -> ZERO resource reads, ZERO spec/palette re-decodes, focus border painted!
        val f2 = scene(2L, ChartModel.Selection(0, 1), ChartModel.Selection(0, 0)).also {
            it.dirty = intArrayOf(2, 3)
        }
        NvSceneCapture.capture(f2.reader(), lookup, state, registry)
        val tmSnap2 = state[f2.id(2)]?.component as NvChartsSnapshot
        val hmSnap2 = state[f2.id(3)]?.component as NvChartsSnapshot
        assertEquals("selection change must not re-read spec", 2, specReads)
        assertEquals("selection change must not re-read palette", 2, paletteReads)
        assertSame(tmSnap1.specBytes, tmSnap2.specBytes)
        assertSame(tmSnap1.paletteBytes, tmSnap2.paletteBytes)
        assertSame(hmSnap1.specBytes, hmSnap2.specBytes)
        assertSame(hmSnap1.paletteBytes, hmSnap2.paletteBytes)
        assertEquals(ChartModel.Selection(0, 1), tmSnap2.selected)
        assertEquals(ChartModel.Selection(0, 0), hmSnap2.selected)

        val tmFocusPx = countPlotPixels(render(tmPainter, tmSnap2), tmPlot, bgArgb, focusArgb)
        val hmFocusPx = countPlotPixels(render(hmPainter, hmSnap2), hmPlot, bgArgb, focusArgb)
        assertEquals("treemap spec must not be re-decoded on selection change", 1, tmPainter.specDecodeCount)
        assertEquals("treemap palette must not be re-decoded on selection change", 1, tmPainter.paletteDecodeCount)
        assertEquals("heatmap spec must not be re-decoded on selection change", 1, hmPainter.specDecodeCount)
        assertEquals("heatmap palette must not be re-decoded on selection change", 1, hmPainter.paletteDecodeCount)
        assertTrue("selected treemap tile must paint focus border pixels ($tmFocusPx)", tmFocusPx > 20)
        assertTrue("selected heatmap cell must paint focus border pixels ($hmFocusPx)", hmFocusPx > 20)

        // Frame 3: clear selection -> still zero re-decodes, focus border removed
        val f3 = scene(3L, null, null).also { it.dirty = intArrayOf(2, 3) }
        NvSceneCapture.capture(f3.reader(), lookup, state, registry)
        val tmSnap3 = state[f3.id(2)]?.component as NvChartsSnapshot
        val hmSnap3 = state[f3.id(3)]?.component as NvChartsSnapshot
        assertNull(tmSnap3.selected)
        assertNull(hmSnap3.selected)
        assertEquals(0, countPlotPixels(render(tmPainter, tmSnap3), tmPlot, bgArgb, focusArgb))
        assertEquals(0, countPlotPixels(render(hmPainter, hmSnap3), hmPlot, bgArgb, focusArgb))
        assertEquals(1, tmPainter.specDecodeCount)
        assertEquals(1, tmPainter.paletteDecodeCount)
        assertEquals(1, hmPainter.specDecodeCount)
        assertEquals(1, hmPainter.paletteDecodeCount)
    }

    @Test
    fun matchesCanonical160x96CrossHostChartParityMatrix() {
        val comp = NvChartsComposeComponent()
        val registry = NvComposeComponentRegistry().register(comp)
        val state = NvSceneState()
        val cases = listOf(
            "stacked_bar" to ChartTestFixtures.canonicalStackedBarSpec(),
            "area" to ChartTestFixtures.canonicalAreaSpec(),
            "heatmap" to ChartTestFixtures.canonicalHeatmapSpec(),
        )
        val palBytes = ChartTestFixtures.canonicalDarkPaletteBytes()
        val lookup = { id: Int ->
            when {
                id == 99 -> NvResource(NvChartsTables.Chart.PALETTE_RESOURCE_KIND, ByteBuffer.wrap(palBytes))
                id - 10 in cases.indices ->
                    NvResource(NvChartsTables.Chart.SPEC_RESOURCE_KIND, ByteBuffer.wrap(cases[id - 10].second))
                else -> null
            }
        }
        val scene = TestScene(capacity = 8, frameId = 1L, epoch = 1)
        val tbl = scene.table(NvChartsTables.Chart.KEY, NvChartsTables.Chart.WORDS)
        cases.indices.forEach { i ->
            val node = 2 + i
            scene.node(node, 1, 0f, i * 100f, ChartTestFixtures.PARITY_WIDTH.toFloat(), ChartTestFixtures.PARITY_HEIGHT.toFloat())
            tbl.set(node, NvChartsTables.Chart.SPEC, 10 + i).set(node, NvChartsTables.Chart.PALETTE, 99)
            scene.primary(node, 0)
        }
        NvSceneCapture.capture(scene.reader(), lookup, state, registry)

        val painter = comp.createPainter()
        cases.forEachIndexed { i, (name, _) ->
            val snap = state[scene.id(2 + i)]?.component as NvChartsSnapshot
            val img = ImageBitmap(ChartTestFixtures.PARITY_WIDTH, ChartTestFixtures.PARITY_HEIGHT)
            val drawScope = CanvasDrawScope()
            drawScope.draw(
                Density(1f),
                LayoutDirection.Ltr,
                Canvas(img),
                Size(ChartTestFixtures.PARITY_WIDTH.toFloat(), ChartTestFixtures.PARITY_HEIGHT.toFloat()),
            ) {
                painter.draw(this, snap)
            }
            val bmp: Bitmap = img.asAndroidBitmap()
            ChartTestFixtures.verifyCanonicalChartParity(name, bmp)
        }
    }
}
