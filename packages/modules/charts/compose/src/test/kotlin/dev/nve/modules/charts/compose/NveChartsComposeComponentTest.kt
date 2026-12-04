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
import dev.nve.host.Xxh64
import dev.nve.modules.charts.ChartModel
import dev.nve.modules.charts.generated.NveChartSpec
import dev.nve.modules.charts.generated.NveChartsTables
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.nio.charset.StandardCharsets

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class NveChartsComposeComponentTest {
    private fun f(v: Float): Int = java.lang.Float.floatToRawIntBits(v)

    private fun appendStr(out: MutableList<Int>, s: String) {
        val utf8 = s.toByteArray(StandardCharsets.UTF_8)
        out.add(utf8.size)
        val padded = ((utf8.size + 3) shr 2) * 4
        var i = 0
        while (i < padded) {
            var w = 0
            for (b in 0 until 4) {
                if (i + b < utf8.size) w = w or ((utf8[i + b].toInt() and 0xFF) shl (b * 8))
            }
            out.add(w)
            i += 4
        }
    }

    private fun buildSpec(kind: ChartModel.Kind): ByteArray {
        val ops = ArrayList<Int>()
        var count = 0
        when (kind) {
            ChartModel.Kind.TREEMAP -> {
                ops.addAll(listOf(NveChartSpec.OP_TREEMAP_GROUP, 0, 0, 0)); appendStr(ops, "Core"); count++
                ops.addAll(listOf(NveChartSpec.OP_TREEMAP_TILE, 0, f(25f), 1, 0))
                appendStr(ops, "charts"); appendStr(ops, "L2"); count++
            }
            ChartModel.Kind.HEATMAP -> {
                ops.addAll(listOf(NveChartSpec.OP_HEATMAP_CELL, 0, 0, f(2f), 1, 0))
                appendStr(ops, "L2"); count++
            }
            else -> {
                ops.addAll(listOf(NveChartSpec.OP_AXIS_LABEL, ChartModel.AXIS_X, 0)); appendStr(ops, "Q1"); count++
                ops.addAll(listOf(NveChartSpec.OP_AXIS_LABEL, ChartModel.AXIS_X, 1)); appendStr(ops, "Q2"); count++
                ops.addAll(listOf(NveChartSpec.OP_SERIES_META, 0, 0, ChartModel.SERIES_FLAG_AREA_FILL))
                appendStr(ops, "S0"); count++
                ops.addAll(listOf(NveChartSpec.OP_DATA_POINT, 0, f(0f), f(30f))); appendStr(ops, ""); count++
                ops.addAll(listOf(NveChartSpec.OP_DATA_POINT, 0, f(1f), f(80f))); appendStr(ops, ""); count++
            }
        }
        val flags = ChartModel.FLAG_SHOW_AXES or ChartModel.FLAG_SHOW_GRID
        val buf = ByteBuffer.allocate((10 + ops.size) * 4).order(ByteOrder.LITTLE_ENDIAN)
        buf.putInt(0, count)
        buf.putInt(12, kind.wireValue)
        buf.putInt(16, flags)
        buf.putInt(28, ChartModel.TreemapWeighting.SQRT.wireValue)
        for (i in ops.indices) buf.putInt(40 + i * 4, ops[i])
        val bytes = buf.array()
        val hash = Xxh64.hash(bytes, 12, bytes.size - 12, 0L)
        buf.putInt(4, hash.toInt())
        buf.putInt(8, (hash ushr 32).toInt())
        return bytes
    }

    @Test
    fun capturesAndRendersAllSevenChartKindsAndReusesSpecBytes() {
        val comp = NveChartsComposeComponent()
        val registry = NveComposeComponentRegistry().register(comp)
        val state = NveSceneState()
        val kinds = ChartModel.Kind.values()
        val specs = kinds.associateWith { buildSpec(it) }
        var specReads = 0

        val lookup = { id: Int ->
            val idx = id - 10
            if (idx in kinds.indices) {
                specReads++
                NveResource(NveChartsTables.Chart.SPEC_RESOURCE_KIND, ByteBuffer.wrap(specs[kinds[idx]]!!))
            } else {
                null
            }
        }

        fun makeScene(frameId: Long, titleSuffix: String): TestScene {
            val s = TestScene(capacity = 16, frameId = frameId, epoch = 1)
            val tbl = s.table(NveChartsTables.Chart.KEY, NveChartsTables.Chart.WORDS)
            kinds.forEachIndexed { i, kind ->
                val node = 2 + i
                s.node(node, 1, 0f, i * 100f, 200f, 90f)
                tbl.set(node, NveChartsTables.Chart.SPEC, 10 + i)
                    .set(node, NveChartsTables.Chart.TITLE, kind.name + titleSuffix)
                s.primary(node, 0)
            }
            return s
        }

        val s1 = makeScene(1L, "")
        NveSceneCapture.capture(s1.reader(), lookup, state, registry)
        assertEquals(kinds.size, specReads)

        val painter = comp.createPainter()
        kinds.forEachIndexed { i, kind ->
            val snap = state[s1.id(2 + i)]?.component as? NveChartsSnapshot
            assertNotNull("snapshot present for $kind", snap)
            val img = ImageBitmap(200, 90)
            CanvasDrawScope().draw(Density(1f), LayoutDirection.Ltr, Canvas(img), Size(200f, 90f)) {
                painter.draw(this, snap!!)
            }
            val pm = img.toPixelMap()
            var nonBg = 0
            val bg = pm[1, 1].toArgb()
            assertTrue("non-transparent background for $kind", (bg ushr 24) == 0xFF)
            for (y in 0 until 90) {
                for (x in 0 until 200) {
                    if (pm[x, y].toArgb() != bg) nonBg++
                }
            }
            assertTrue("chart $kind painted non-background geometry ($nonBg px)", nonBg > 100)
        }

        // Frame 2: only title changes on node 2 -> specBytes reused without re-reading resource.
        val snapBefore = state[s1.id(2)]?.component as NveChartsSnapshot
        val s2 = makeScene(2L, "-v2").also { it.dirty = intArrayOf(2) }
        NveSceneCapture.capture(s2.reader(), lookup, state, registry)
        val snapAfter = state[s2.id(2)]?.component as NveChartsSnapshot
        assertEquals(kinds.size, specReads)
        assertSame(snapBefore.specBytes, snapAfter.specBytes)
        assertEquals("BAR-v2", snapAfter.title)
    }
}
