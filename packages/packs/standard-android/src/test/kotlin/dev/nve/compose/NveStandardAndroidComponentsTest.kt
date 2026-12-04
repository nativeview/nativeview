package dev.nve.compose

import android.graphics.Bitmap
import android.view.View
import android.widget.FrameLayout
import android.widget.ImageView
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Canvas
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.drawscope.CanvasDrawScope
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.graphics.toPixelMap
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.LayoutDirection
import dev.nve.android.NveAndroidPaintView
import dev.nve.android.NveSceneRenderer
import dev.nve.android.TestResourceHost
import dev.nve.android.TestScene
import dev.nve.android.imageSourceBytes
import dev.nve.host.Xxh64
import dev.nve.host.generated.NveTables
import dev.nve.modules.canvas.DrawList
import dev.nve.modules.canvas.NveCanvasAndroidComponent
import dev.nve.modules.canvas.compose.NveCanvasComposeComponent
import dev.nve.modules.canvas.generated.NveCanvasTables
import dev.nve.modules.charts.ChartModel
import dev.nve.modules.charts.NveChartsAndroidComponent
import dev.nve.modules.charts.compose.NveChartsComposeComponent
import dev.nve.modules.charts.generated.NveChartSpec
import dev.nve.modules.charts.generated.NveChartsTables
import dev.nve.modules.datetext.NveDateTextAndroidComponent
import dev.nve.modules.datetext.compose.NveDateTextComposeComponent
import dev.nve.modules.datetext.generated.NveDateTextTables
import dev.nve.modules.gauge.NveGaugeAndroidComponent
import dev.nve.modules.gauge.compose.NveGaugeComposeComponent
import dev.nve.modules.gauge.generated.NveGaugeTables
import dev.nve.modules.image.ImageSource
import dev.nve.modules.image.NveImageAndroidComponent
import dev.nve.modules.image.compose.NveImageComposeComponent
import dev.nve.modules.image.compose.NveImageSnapshot
import dev.nve.modules.image.compose.NveImageSourceData
import dev.nve.modules.image.generated.NveImageTables
import dev.nve.modules.progress.NveProgressAndroidComponent
import dev.nve.modules.progress.compose.NveProgressComposeComponent
import dev.nve.modules.progress.generated.NveProgressTables
import dev.nve.modules.svg.NveSvgAndroidComponent
import dev.nve.modules.svg.SvgFixture
import dev.nve.modules.svg.SvgPicture
import dev.nve.modules.svg.compose.NveSvgComposeComponent
import dev.nve.modules.svg.generated.NveSvgTables
import dev.nve.modules.toggle.NveToggleAndroidComponent
import dev.nve.modules.toggle.compose.NveToggleComposeComponent
import dev.nve.modules.toggle.generated.NveToggleTables
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.nio.charset.StandardCharsets

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class NveStandardAndroidComponentsTest {
    private fun packRgba(r: Int, g: Int, b: Int, a: Int): Int =
        (r and 0xFF) or ((g and 0xFF) shl 8) or ((b and 0xFF) shl 16) or ((a and 0xFF) shl 24)

    private fun buildDrawListBytes(): ByteArray {
        val b = ByteBuffer.allocate(DrawList.HEADER_SIZE + 24).order(ByteOrder.LITTLE_ENDIAN)
        b.putInt(1) // opCount = 1
        b.putInt(DrawList.OP_FILL_RECT)
        b.putFloat(2f).putFloat(2f).putFloat(76f).putFloat(76f)
        b.putInt(packRgba(56, 189, 248, 255))
        return b.array()
    }

    private fun buildBarChartBytes(): ByteArray {
        val ops = ArrayList<Int>()
        fun appendStr(s: String) {
            val utf8 = s.toByteArray(StandardCharsets.UTF_8)
            ops.add(utf8.size)
            val padded = ((utf8.size + 3) shr 2) * 4
            var i = 0
            while (i < padded) {
                var w = 0
                for (b in 0 until 4) {
                    if (i + b < utf8.size) w = w or ((utf8[i + b].toInt() and 0xFF) shl (b * 8))
                }
                ops.add(w)
                i += 4
            }
        }
        ops.addAll(listOf(NveChartSpec.OP_SERIES_META, 0, 0, 0)); appendStr("S0")
        ops.addAll(listOf(NveChartSpec.OP_DATA_POINT, 0, java.lang.Float.floatToRawIntBits(0f), java.lang.Float.floatToRawIntBits(60f))); appendStr("")
        ops.addAll(listOf(NveChartSpec.OP_DATA_POINT, 0, java.lang.Float.floatToRawIntBits(1f), java.lang.Float.floatToRawIntBits(90f))); appendStr("")
        val buf = ByteBuffer.allocate((10 + ops.size) * 4).order(ByteOrder.LITTLE_ENDIAN)
        buf.putInt(0, 3)
        buf.putInt(12, ChartModel.Kind.BAR.wireValue)
        buf.putInt(16, ChartModel.FLAG_SHOW_AXES or ChartModel.FLAG_SHOW_GRID)
        buf.putInt(28, ChartModel.TreemapWeighting.SQRT.wireValue)
        for (i in ops.indices) buf.putInt(40 + i * 4, ops[i])
        val bytes = buf.array()
        val hash = Xxh64.hash(bytes, 12, bytes.size - 12, 0L)
        buf.putInt(4, hash.toInt())
        buf.putInt(8, (hash ushr 32).toInt())
        return bytes
    }

    private fun drawAndroidBitmap(v: View, w: Int, h: Int): Bitmap {
        v.measure(
            View.MeasureSpec.makeMeasureSpec(w, View.MeasureSpec.EXACTLY),
            View.MeasureSpec.makeMeasureSpec(h, View.MeasureSpec.EXACTLY),
        )
        v.layout(0, 0, w, h)
        val bmp = Bitmap.createBitmap(w, h, Bitmap.Config.ARGB_8888)
        v.draw(android.graphics.Canvas(bmp))
        return bmp
    }

    private fun countNonZeroAndroid(bmp: Bitmap): Int {
        var count = 0
        for (y in 0 until bmp.height) {
            for (x in 0 until bmp.width) {
                if ((bmp.getPixel(x, y) ushr 24) != 0) count++
            }
        }
        return count
    }

    private fun countNonZeroCompose(img: ImageBitmap): Int {
        val pm = img.toPixelMap()
        var count = 0
        for (y in 0 until img.height) {
            for (x in 0 until img.width) {
                if ((pm[x, y].toArgb() ushr 24) != 0) count++
            }
        }
        return count
    }

    @Test
    fun standardPackRegistersResolvesAndPaintsAllSevenComponentsInOneScene() {
        val compose = NveStandardAndroidComponents.composeRegistry()
        val android = NveStandardAndroidComponents.androidRegistry()
        assertEquals(8, compose.size)
        assertEquals(8, android.size())

        val svgBytes = SvgFixture.picture
        val drawListBytes = buildDrawListBytes()
        val chartSpecBytes = buildBarChartBytes()

        val scene = TestScene(capacity = 16, frameId = 1L, epoch = 1)
            .node(2, 1, 0f, 0f, 100f, 100f) // svg
            .node(3, 1, 110f, 0f, 80f, 80f) // canvas
            .node(4, 1, 200f, 0f, 60f, 32f) // toggle
            .node(5, 1, 270f, 0f, 80f, 80f) // gauge
            .node(6, 1, 0f, 110f, 100f, 16f) // progress
            .node(7, 1, 110f, 110f, 140f, 32f) // date-text
            .node(8, 1, 0f, 150f, 200f, 90f) // charts
            .node(9, 1, 210f, 150f, 40f, 40f) // image

        scene.table(NveTables.Typography.KEY, NveTables.Typography.WORDS)
            .set(1, NveTables.Typography.COLOR, packRgba(240, 240, 245, 255))
            .set(1, NveTables.Typography.FONT_SIZE, 16f)
        val svgTbl = scene.table(NveSvgTables.Svg.KEY, NveSvgTables.Svg.WORDS)
        val canvasTbl = scene.table(NveCanvasTables.Canvas.KEY, NveCanvasTables.Canvas.WORDS)
        val toggleTbl = scene.table(NveToggleTables.Toggle.KEY, NveToggleTables.Toggle.WORDS)
        val gaugeTbl = scene.table(NveGaugeTables.Gauge.KEY, NveGaugeTables.Gauge.WORDS)
        val progressTbl = scene.table(NveProgressTables.Progress.KEY, NveProgressTables.Progress.WORDS)
        val dateTextTbl = scene.table(NveDateTextTables.DateText.KEY, NveDateTextTables.DateText.WORDS)
        val chartsTbl = scene.table(NveChartsTables.Chart.KEY, NveChartsTables.Chart.WORDS)
        val imageTbl = scene.table(NveImageTables.Image.KEY, NveImageTables.Image.WORDS)

        svgTbl.set(2, NveSvgTables.Svg.PICTURE, 10)
        canvasTbl.set(3, NveCanvasTables.Canvas.DRAW_LIST, 11)
        toggleTbl.set(4, NveToggleTables.Toggle.CHECKED, true)
        gaugeTbl.set(5, NveGaugeTables.Gauge.VALUE, 75f)
            .set(5, NveGaugeTables.Gauge.MIN, 0f)
            .set(5, NveGaugeTables.Gauge.MAX, 100f)
            .set(5, NveGaugeTables.Gauge.STYLE, NveGaugeTables.Values.GaugeStyle.CIRCULAR)
            .set(5, NveGaugeTables.Gauge.VALUE_TEXT, "75%")
        progressTbl.set(6, NveProgressTables.Progress.VALUE, 60f)
            .set(6, NveProgressTables.Progress.TOTAL, 100f)
            .set(6, NveProgressTables.Progress.TINT, packRgba(59, 130, 246, 255))
        dateTextTbl.set(7, NveDateTextTables.DateText.TARGET_EPOCH_S, 1_781_526_600L)
            .set(7, NveDateTextTables.DateText.MODE, NveDateTextTables.Values.DateTextMode.DATE)
        chartsTbl.set(8, NveChartsTables.Chart.SPEC, 12)
            .set(8, NveChartsTables.Chart.TITLE, "Bench")
        imageTbl.set(9, NveImageTables.Image.SRC, 13)
            .set(9, NveImageTables.Image.ALT, "Pack image")

        scene.primary(2, 1)
            .primary(3, 2)
            .primary(4, 3)
            .primary(5, 4)
            .primary(6, 5)
            .primary(7, 6)
            .primary(8, 7)
            .primary(9, 8)

        val imgWire = imageSourceBytes(0, "asset://pack.png".toByteArray())
        val composeLookup = { id: Int ->
            when (id) {
                10 -> NveResource(SvgPicture.KIND, ByteBuffer.wrap(svgBytes))
                11 -> NveResource(DrawList.KIND, ByteBuffer.wrap(drawListBytes))
                12 -> NveResource(NveChartsTables.Chart.SPEC_RESOURCE_KIND, ByteBuffer.wrap(chartSpecBytes))
                13 -> NveResource(ImageSource.KIND, imgWire)
                else -> null
            }
        }

        // 1. Jetpack Compose: all 7 resolve, capture snapshots, and paint non-empty Skia pixels.
        val state = NveSceneState()
        NveSceneCapture.capture(scene.reader(), composeLookup, state, compose)
        val expectedCompose = listOf(
            2 to Pair(NveSvgComposeComponent::class.java, 100 to 100),
            3 to Pair(NveCanvasComposeComponent::class.java, 80 to 80),
            4 to Pair(NveToggleComposeComponent::class.java, 60 to 32),
            5 to Pair(NveGaugeComposeComponent::class.java, 80 to 80),
            6 to Pair(NveProgressComposeComponent::class.java, 100 to 16),
            7 to Pair(NveDateTextComposeComponent::class.java, 140 to 32),
            8 to Pair(NveChartsComposeComponent::class.java, 200 to 90),
        )
        for ((idx, spec) in expectedCompose) {
            val (klass, dims) = spec
            val node = state[scene.id(idx)]!!
            val comp = compose.componentAtSlot(node.componentSlot) as? NveComposePaintComponent
            assertNotNull("Compose component resolved for node $idx", comp)
            assertTrue("Compose class for node $idx", klass.isInstance(comp))
            val snap = node.component
            assertNotNull("Compose snapshot captured for node $idx", snap)
            val img = ImageBitmap(dims.first, dims.second)
            val painter = comp!!.createPainter()
            CanvasDrawScope().draw(
                Density(1f),
                LayoutDirection.Ltr,
                Canvas(img),
                Size(dims.first.toFloat(), dims.second.toFloat()),
            ) {
                painter.draw(this, snap!!)
            }
            val px = countNonZeroCompose(img)
            assertTrue("Compose node $idx (${klass.simpleName}) painted non-empty pixels ($px)", px > 20)
        }

        val imgNode = state[scene.id(9)]!!
        assertTrue(compose.componentAtSlot(imgNode.componentSlot) is NveImageComposeComponent)
        val imgSnap = imgNode.component as NveImageSnapshot
        assertEquals(NveImageSourceData.Url("asset://pack.png"), imgSnap.source)

        // 2. Android Views: all 7 paint leaves + native ImageView resolve and render.
        val host = TestResourceHost()
        host.put(10, SvgPicture.KIND, ByteBuffer.wrap(svgBytes))
        host.put(11, DrawList.KIND, ByteBuffer.wrap(drawListBytes))
        host.put(12, NveChartsTables.Chart.SPEC_RESOURCE_KIND, ByteBuffer.wrap(chartSpecBytes))
        host.put(13, ImageSource.KIND, imgWire)

        val context = RuntimeEnvironment.getApplication()
        val renderer = NveSceneRenderer(context, FrameLayout(context), 1f, android)
        renderer.apply(scene.reader(), host)

        val expectedAndroid = listOf(
            2 to Pair(NveSvgAndroidComponent::class.java, 100 to 100),
            3 to Pair(NveCanvasAndroidComponent::class.java, 80 to 80),
            4 to Pair(NveToggleAndroidComponent::class.java, 60 to 32),
            5 to Pair(NveGaugeAndroidComponent::class.java, 80 to 80),
            6 to Pair(NveProgressAndroidComponent::class.java, 100 to 16),
            7 to Pair(NveDateTextAndroidComponent::class.java, 140 to 32),
            8 to Pair(NveChartsAndroidComponent::class.java, 200 to 90),
        )
        for ((idx, spec) in expectedAndroid) {
            val (klass, dims) = spec
            val pv = renderer.viewOf(scene.id(idx)) as NveAndroidPaintView
            assertTrue("Android class for node $idx", klass.isInstance(pv.component()))
            val bmp = drawAndroidBitmap(pv, dims.first, dims.second)
            val px = countNonZeroAndroid(bmp)
            assertTrue("Android Views node $idx (${klass.simpleName}) painted non-empty pixels ($px)", px > 20)
        }
        val iv = renderer.viewOf(scene.id(9)) as ImageView
        assertEquals("Pack image", iv.contentDescription)
    }
}
