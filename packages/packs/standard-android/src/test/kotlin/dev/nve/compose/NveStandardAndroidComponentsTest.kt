package dev.nve.compose

import android.graphics.Bitmap
import android.graphics.drawable.BitmapDrawable
import android.view.View
import android.widget.EditText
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
import dev.nve.host.Rgba
import dev.nve.host.generated.NveTables
import dev.nve.modules.canvas.DrawList
import dev.nve.modules.canvas.NveCanvasAndroidComponent
import dev.nve.modules.canvas.compose.NveCanvasComposeComponent
import dev.nve.modules.canvas.generated.NveCanvasTables
import dev.nve.modules.charts.ChartLayout
import dev.nve.modules.charts.ChartModel
import dev.nve.modules.charts.ChartTestFixtures
import dev.nve.modules.charts.NveChartsAndroidComponent
import dev.nve.modules.charts.compose.NveChartsComposeComponent
import dev.nve.modules.charts.generated.NveChartsTables
import dev.nve.modules.datetext.NveDateTextAndroidComponent
import dev.nve.modules.datetext.compose.NveDateTextComposeComponent
import dev.nve.modules.datetext.generated.NveDateTextTables
import dev.nve.modules.gauge.NveGaugeAndroidComponent
import dev.nve.modules.gauge.compose.NveGaugeComposeComponent
import dev.nve.modules.gauge.generated.NveGaugeTables
import dev.nve.modules.image.ImageSource
import dev.nve.modules.image.NveBitmapCache
import dev.nve.modules.image.NveImageAndroidComponent
import dev.nve.modules.image.compose.NveImageComposeComponent
import dev.nve.modules.image.compose.NveImageSnapshot
import dev.nve.modules.image.compose.NveImageSourceData
import dev.nve.modules.image.generated.NveImageTables
import dev.nve.modules.image.imageSourceBytes
import dev.nve.modules.progress.NveProgressAndroidComponent
import dev.nve.modules.progress.compose.NveProgressComposeComponent
import dev.nve.modules.progress.generated.NveProgressTables
import dev.nve.modules.svg.NveSvgAndroidComponent
import dev.nve.modules.svg.SvgFixture
import dev.nve.modules.svg.SvgPicture
import dev.nve.modules.svg.compose.NveSvgComposeComponent
import dev.nve.modules.svg.generated.NveSvgTables
import dev.nve.modules.textinput.NveTextInputAndroidComponent
import dev.nve.modules.textinput.compose.NveTextInputComposeComponent
import dev.nve.modules.textinput.compose.NveTextInputSnapshot
import dev.nve.modules.textinput.generated.NveTextInputTables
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
import java.io.ByteArrayOutputStream
import java.nio.ByteBuffer
import java.nio.ByteOrder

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

    private fun countNonBgComposePlot(img: ImageBitmap, plot: ChartLayout.Rect, bgArgb: Int): Int {
        val pm = img.toPixelMap()
        val x0 = plot.x.toInt().coerceAtLeast(0)
        val y0 = plot.y.toInt().coerceAtLeast(0)
        val x1 = kotlin.math.ceil(plot.right().toDouble()).toInt().coerceAtMost(img.width)
        val y1 = kotlin.math.ceil(plot.bottom().toDouble()).toInt().coerceAtMost(img.height)
        var count = 0
        for (y in y0 until y1) {
            for (x in x0 until x1) {
                if (pm[x, y].toArgb() != bgArgb) count++
            }
        }
        return count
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

    private fun pngBytes(argb: Int, w: Int = 4, h: Int = 4): ByteArray {
        val bmp = Bitmap.createBitmap(w, h, Bitmap.Config.ARGB_8888).apply { eraseColor(argb) }
        val out = ByteArrayOutputStream()
        bmp.compress(Bitmap.CompressFormat.PNG, 100, out)
        return out.toByteArray()
    }

    @Test
    fun standardPackRegistersResolvesAndPaintsAllNineComponentsInOneScene() {
        val compose = NveStandardAndroidComponents.composeRegistry()
        val android = NveStandardAndroidComponents.androidRegistry()
        assertEquals(9, compose.size)
        assertEquals(9, android.size())

        val svgBytes = SvgFixture.picture
        val drawListBytes = buildDrawListBytes()
        val chartSpecBytes = ChartTestFixtures.sampleSpec(ChartModel.Kind.BAR)
        val chartSpecDecoded = ChartModel.Spec.decode(chartSpecBytes)!!
        val chartPlot = ChartLayout.computePlotRect(chartSpecDecoded, 200f, 90f, 1f)
        val defaultBgArgb = Rgba.toArgb(ChartModel.Palette.DEFAULT_DARK.bg)

        val scene = TestScene(capacity = 16, frameId = 1L, epoch = 1)
            .node(2, 1, 0f, 0f, 100f, 100f) // svg
            .node(3, 1, 110f, 0f, 80f, 80f) // canvas
            .node(4, 1, 200f, 0f, 60f, 32f) // toggle
            .node(5, 1, 270f, 0f, 80f, 80f) // gauge
            .node(6, 1, 0f, 110f, 100f, 16f) // progress
            .node(7, 1, 110f, 110f, 140f, 32f) // date-text
            .node(8, 1, 0f, 150f, 200f, 90f) // charts
            .node(9, 1, 210f, 150f, 40f, 40f) // image
            .node(10, 1, 0f, 250f, 200f, 40f) // text-input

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
        val inputTbl = scene.table(NveTextInputTables.TextInput.KEY, NveTextInputTables.TextInput.WORDS)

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
        inputTbl.set(10, NveTextInputTables.TextInput.VALUE, "hello pack")
            .set(10, NveTextInputTables.TextInput.PLACEHOLDER, "Enter text")

        scene.primary(2, 1)
            .primary(3, 2)
            .primary(4, 3)
            .primary(5, 4)
            .primary(6, 5)
            .primary(7, 6)
            .primary(8, 7)
            .primary(9, 8)
            .primary(10, 9)

        val imgColor = 0xFF0EA5E9.toInt()
        val imgPng = pngBytes(imgColor)
        val imgWire = imageSourceBytes(1, imgPng)
        val composeLookup = { id: Int ->
            when (id) {
                10 -> NveResource(SvgPicture.KIND, ByteBuffer.wrap(svgBytes))
                11 -> NveResource(DrawList.KIND, ByteBuffer.wrap(drawListBytes))
                12 -> NveResource(NveChartsTables.Chart.SPEC_RESOURCE_KIND, ByteBuffer.wrap(chartSpecBytes))
                13 -> NveResource(ImageSource.KIND, imgWire)
                else -> null
            }
        }

        // 1. Jetpack Compose: all 8 resolve, capture snapshots, and paint/decode real pixels.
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
            if (idx == 8) {
                val nonBg = countNonBgComposePlot(img, chartPlot, defaultBgArgb)
                assertTrue("Compose chart node painted non-background plot pixels ($nonBg)", nonBg > 40)
            } else {
                val px = countNonZeroCompose(img)
                assertTrue("Compose node $idx (${klass.simpleName}) painted non-empty pixels ($px)", px > 20)
            }
        }

        val imgNode = state[scene.id(9)]!!
        assertTrue(compose.componentAtSlot(imgNode.componentSlot) is NveImageComposeComponent)
        val imgSnap = imgNode.component as NveImageSnapshot
        val encoded = imgSnap.source as NveImageSourceData.Encoded
        val composeDecoded = NveBitmapCache(4 * 1024 * 1024).peekOrDecodeTiny(
            RuntimeEnvironment.getApplication(),
            NveBitmapCache.encodedKey(imgSnap.resourceId, encoded.bytes.bytes),
            encoded.bytes.bytes,
            null,
            40,
            40,
            imgSnap.fit,
        )
        assertNotNull("Compose image decoded real inline PNG", composeDecoded)
        assertEquals(imgColor, composeDecoded!!.getPixel(1, 1))

        val inputNode = state[scene.id(10)]!!
        assertTrue(compose.componentAtSlot(inputNode.componentSlot) is NveTextInputComposeComponent)
        val inputSnap = inputNode.component as NveTextInputSnapshot
        assertEquals("hello pack", inputSnap.value)
        assertEquals("Enter text", inputSnap.placeholder)

        // 2. Android Views: all 9 components (7 paint leaves + ImageView + EditText) resolve and render.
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
            if (idx == 8) {
                val nonBg = ChartTestFixtures.countPlotPixels(bmp, chartPlot, defaultBgArgb, 0)
                assertTrue("Android Views chart node painted non-background plot pixels ($nonBg)", nonBg > 40)
            } else {
                val px = countNonZeroAndroid(bmp)
                assertTrue("Android Views node $idx (${klass.simpleName}) painted non-empty pixels ($px)", px > 20)
            }
        }
        val iv = renderer.viewOf(scene.id(9)) as ImageView
        assertEquals("Pack image", iv.contentDescription)
        val ivBmp = (iv.drawable as? BitmapDrawable)?.bitmap
        assertNotNull("Android Views ImageView decoded inline PNG", ivBmp)
        assertEquals(imgColor, ivBmp!!.getPixel(1, 1))

        val edit = renderer.viewOf(scene.id(10)) as EditText
        assertEquals("hello pack", edit.text.toString())
        assertEquals("Enter text", edit.hint.toString())
    }

    @Test
    fun standardPackPaintsNonBackgroundPlotPixelsForAllSevenChartKinds() {
        val kinds = ChartModel.Kind.values()
        val bgRgba = ChartTestFixtures.packRgba(18, 18, 22, 255)
        val s0Rgba = ChartTestFixtures.packRgba(56, 189, 248, 255)
        val s1Rgba = ChartTestFixtures.packRgba(249, 115, 22, 255)
        val bgArgb = Rgba.toArgb(bgRgba)
        val s0Argb = Rgba.toArgb(s0Rgba)
        val palBytes = ChartTestFixtures.palette(bgRgba, s0Rgba, s1Rgba)
        val rawSpecs = kinds.map { ChartTestFixtures.sampleSpec(it) }
        val decoded = rawSpecs.map { ChartModel.Spec.decode(it)!! }

        val scene = TestScene(capacity = 16, frameId = 1L, epoch = 1)
        val chartsTbl = scene.table(NveChartsTables.Chart.KEY, NveChartsTables.Chart.WORDS)
        val host = TestResourceHost()
        host.put(99, NveChartsTables.Chart.PALETTE_RESOURCE_KIND, ByteBuffer.wrap(palBytes))
        kinds.forEachIndexed { i, kind ->
            val node = 2 + i
            scene.node(node, 1, 0f, i * 100f, 200f, 90f)
            chartsTbl.set(node, NveChartsTables.Chart.SPEC, 10 + i)
                .set(node, NveChartsTables.Chart.PALETTE, 99)
                .set(node, NveChartsTables.Chart.TITLE, kind.name)
            scene.primary(node, 0)
            host.put(10 + i, NveChartsTables.Chart.SPEC_RESOURCE_KIND, ByteBuffer.wrap(rawSpecs[i]))
        }

        val compose = NveStandardAndroidComponents.composeRegistry()
        val state = NveSceneState()
        NveSceneCapture.capture(scene.reader(), { id ->
            when {
                id == 99 -> NveResource(NveChartsTables.Chart.PALETTE_RESOURCE_KIND, ByteBuffer.wrap(palBytes))
                id - 10 in kinds.indices -> NveResource(NveChartsTables.Chart.SPEC_RESOURCE_KIND, ByteBuffer.wrap(rawSpecs[id - 10]))
                else -> null
            }
        }, state, compose)

        val context = RuntimeEnvironment.getApplication()
        val renderer = NveSceneRenderer(context, FrameLayout(context), 1f, NveStandardAndroidComponents.androidRegistry())
        renderer.apply(scene.reader(), host)

        kinds.forEachIndexed { i, kind ->
            val plot = ChartLayout.computePlotRect(decoded[i], 200f, 90f, 1f)
            // Android Views
            val pv = renderer.viewOf(scene.id(2 + i)) as NveAndroidPaintView
            val bmp = drawAndroidBitmap(pv, 200, 90)
            assertEquals(bgArgb, bmp.getPixel(1, 1))
            val androidNonBg = ChartTestFixtures.countPlotPixels(bmp, plot, bgArgb, 0)
            val androidS0 = ChartTestFixtures.countPlotPixels(bmp, plot, bgArgb, s0Argb)
            assertTrue("Android $kind non-bg plot pixels ($androidNonBg)", androidNonBg > 40)
            assertTrue("Android $kind series0 pixels ($androidS0)", androidS0 > 20)

            // Jetpack Compose
            val node = state[scene.id(2 + i)]!!
            val comp = compose.componentAtSlot(node.componentSlot) as NveComposePaintComponent
            val img = ImageBitmap(200, 90)
            val painter = comp.createPainter()
            CanvasDrawScope().draw(Density(1f), LayoutDirection.Ltr, Canvas(img), Size(200f, 90f)) {
                painter.draw(this, node.component!!)
            }
            assertEquals(bgArgb, img.toPixelMap()[1, 1].toArgb())
            val composeNonBg = countNonBgComposePlot(img, plot, bgArgb)
            assertTrue("Compose $kind non-bg plot pixels ($composeNonBg)", composeNonBg > 40)
        }
    }
}
