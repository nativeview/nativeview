package io.github.nativeview.compose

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
import io.github.nativeview.android.NvAndroidPaintView
import io.github.nativeview.android.NvSceneRenderer
import io.github.nativeview.android.TestResourceHost
import io.github.nativeview.android.TestScene
import io.github.nativeview.host.Rgba
import io.github.nativeview.host.generated.NvTables
import io.github.nativeview.modules.canvas.DrawList
import io.github.nativeview.modules.canvas.NvCanvasAndroidComponent
import io.github.nativeview.modules.canvas.compose.NvCanvasComposeComponent
import io.github.nativeview.modules.canvas.generated.NvCanvasTables
import io.github.nativeview.modules.charts.ChartLayout
import io.github.nativeview.modules.charts.ChartModel
import io.github.nativeview.modules.charts.ChartTestFixtures
import io.github.nativeview.modules.charts.NvChartsAndroidComponent
import io.github.nativeview.modules.charts.compose.NvChartsComposeComponent
import io.github.nativeview.modules.charts.generated.NvChartsTables
import io.github.nativeview.modules.datetext.NvDateTextAndroidComponent
import io.github.nativeview.modules.datetext.compose.NvDateTextComposeComponent
import io.github.nativeview.modules.datetext.generated.NvDateTextTables
import io.github.nativeview.modules.gauge.NvGaugeAndroidComponent
import io.github.nativeview.modules.gauge.compose.NvGaugeComposeComponent
import io.github.nativeview.modules.gauge.generated.NvGaugeTables
import io.github.nativeview.modules.image.ImageSource
import io.github.nativeview.modules.image.NvBitmapCache
import io.github.nativeview.modules.image.NvImageAndroidComponent
import io.github.nativeview.modules.image.compose.NvImageComposeComponent
import io.github.nativeview.modules.image.compose.NvImageSnapshot
import io.github.nativeview.modules.image.compose.NvImageSourceData
import io.github.nativeview.modules.image.generated.NvImageTables
import io.github.nativeview.modules.image.imageSourceBytes
import io.github.nativeview.modules.progress.NvProgressAndroidComponent
import io.github.nativeview.modules.progress.compose.NvProgressComposeComponent
import io.github.nativeview.modules.progress.generated.NvProgressTables
import io.github.nativeview.modules.svg.NvSvgAndroidComponent
import io.github.nativeview.modules.svg.SvgFixture
import io.github.nativeview.modules.svg.SvgPicture
import io.github.nativeview.modules.svg.compose.NvSvgComposeComponent
import io.github.nativeview.modules.svg.generated.NvSvgTables
import io.github.nativeview.modules.textinput.NvTextInputAndroidComponent
import io.github.nativeview.modules.textinput.compose.NvTextInputComposeComponent
import io.github.nativeview.modules.textinput.compose.NvTextInputSnapshot
import io.github.nativeview.modules.textinput.generated.NvTextInputTables
import io.github.nativeview.modules.toggle.NvToggleAndroidComponent
import io.github.nativeview.modules.toggle.compose.NvToggleComposeComponent
import io.github.nativeview.modules.toggle.generated.NvToggleTables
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
class NvStandardAndroidComponentsTest {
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
        val compose = NvStandardAndroidComponents.composeRegistry()
        val android = NvStandardAndroidComponents.androidRegistry()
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

        scene.table(NvTables.Typography.KEY, NvTables.Typography.WORDS)
            .set(1, NvTables.Typography.COLOR, packRgba(240, 240, 245, 255))
            .set(1, NvTables.Typography.FONT_SIZE, 16f)
        val svgTbl = scene.table(NvSvgTables.Svg.KEY, NvSvgTables.Svg.WORDS)
        val canvasTbl = scene.table(NvCanvasTables.Canvas.KEY, NvCanvasTables.Canvas.WORDS)
        val toggleTbl = scene.table(NvToggleTables.Toggle.KEY, NvToggleTables.Toggle.WORDS)
        val gaugeTbl = scene.table(NvGaugeTables.Gauge.KEY, NvGaugeTables.Gauge.WORDS)
        val progressTbl = scene.table(NvProgressTables.Progress.KEY, NvProgressTables.Progress.WORDS)
        val dateTextTbl = scene.table(NvDateTextTables.DateText.KEY, NvDateTextTables.DateText.WORDS)
        val chartsTbl = scene.table(NvChartsTables.Chart.KEY, NvChartsTables.Chart.WORDS)
        val imageTbl = scene.table(NvImageTables.Image.KEY, NvImageTables.Image.WORDS)
        val inputTbl = scene.table(NvTextInputTables.TextInput.KEY, NvTextInputTables.TextInput.WORDS)

        svgTbl.set(2, NvSvgTables.Svg.PICTURE, 10)
        canvasTbl.set(3, NvCanvasTables.Canvas.DRAW_LIST, 11)
        toggleTbl.set(4, NvToggleTables.Toggle.CHECKED, true)
        gaugeTbl.set(5, NvGaugeTables.Gauge.VALUE, 75f)
            .set(5, NvGaugeTables.Gauge.MIN, 0f)
            .set(5, NvGaugeTables.Gauge.MAX, 100f)
            .set(5, NvGaugeTables.Gauge.STYLE, NvGaugeTables.Values.GaugeStyle.CIRCULAR)
            .set(5, NvGaugeTables.Gauge.VALUE_TEXT, "75%")
        progressTbl.set(6, NvProgressTables.Progress.VALUE, 60f)
            .set(6, NvProgressTables.Progress.TOTAL, 100f)
            .set(6, NvProgressTables.Progress.TINT, packRgba(59, 130, 246, 255))
        dateTextTbl.set(7, NvDateTextTables.DateText.TARGET_EPOCH_S, 1_781_526_600L)
            .set(7, NvDateTextTables.DateText.MODE, NvDateTextTables.Values.DateTextMode.DATE)
        chartsTbl.set(8, NvChartsTables.Chart.SPEC, 12)
            .set(8, NvChartsTables.Chart.TITLE, "Bench")
        imageTbl.set(9, NvImageTables.Image.SRC, 13)
            .set(9, NvImageTables.Image.ALT, "Pack image")
        inputTbl.set(10, NvTextInputTables.TextInput.VALUE, "hello pack")
            .set(10, NvTextInputTables.TextInput.PLACEHOLDER, "Enter text")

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
                10 -> NvResource(SvgPicture.KIND, ByteBuffer.wrap(svgBytes))
                11 -> NvResource(DrawList.KIND, ByteBuffer.wrap(drawListBytes))
                12 -> NvResource(NvChartsTables.Chart.SPEC_RESOURCE_KIND, ByteBuffer.wrap(chartSpecBytes))
                13 -> NvResource(ImageSource.KIND, imgWire)
                else -> null
            }
        }

        // 1. Jetpack Compose: all 8 resolve, capture snapshots, and paint/decode real pixels.
        val state = NvSceneState()
        NvSceneCapture.capture(scene.reader(), composeLookup, state, compose)
        val expectedCompose = listOf(
            2 to Pair(NvSvgComposeComponent::class.java, 100 to 100),
            3 to Pair(NvCanvasComposeComponent::class.java, 80 to 80),
            4 to Pair(NvToggleComposeComponent::class.java, 60 to 32),
            5 to Pair(NvGaugeComposeComponent::class.java, 80 to 80),
            6 to Pair(NvProgressComposeComponent::class.java, 100 to 16),
            7 to Pair(NvDateTextComposeComponent::class.java, 140 to 32),
            8 to Pair(NvChartsComposeComponent::class.java, 200 to 90),
        )
        for ((idx, spec) in expectedCompose) {
            val (klass, dims) = spec
            val node = state[scene.id(idx)]!!
            val comp = compose.componentAtSlot(node.componentSlot) as? NvComposePaintComponent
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
        assertTrue(compose.componentAtSlot(imgNode.componentSlot) is NvImageComposeComponent)
        val imgSnap = imgNode.component as NvImageSnapshot
        val encoded = imgSnap.source as NvImageSourceData.Encoded
        val composeDecoded = NvBitmapCache(4 * 1024 * 1024).peekOrDecodeTiny(
            RuntimeEnvironment.getApplication(),
            NvBitmapCache.encodedKey(imgSnap.resourceId, encoded.bytes.bytes),
            encoded.bytes.bytes,
            null,
            40,
            40,
            imgSnap.fit,
        )
        assertNotNull("Compose image decoded real inline PNG", composeDecoded)
        assertEquals(imgColor, composeDecoded!!.getPixel(1, 1))

        val inputNode = state[scene.id(10)]!!
        assertTrue(compose.componentAtSlot(inputNode.componentSlot) is NvTextInputComposeComponent)
        val inputSnap = inputNode.component as NvTextInputSnapshot
        assertEquals("hello pack", inputSnap.value)
        assertEquals("Enter text", inputSnap.placeholder)

        // 2. Android Views: all 9 components (7 paint leaves + ImageView + EditText) resolve and render.
        val host = TestResourceHost()
        host.put(10, SvgPicture.KIND, ByteBuffer.wrap(svgBytes))
        host.put(11, DrawList.KIND, ByteBuffer.wrap(drawListBytes))
        host.put(12, NvChartsTables.Chart.SPEC_RESOURCE_KIND, ByteBuffer.wrap(chartSpecBytes))
        host.put(13, ImageSource.KIND, imgWire)

        val context = RuntimeEnvironment.getApplication()
        val renderer = NvSceneRenderer(context, FrameLayout(context), 1f, android)
        renderer.apply(scene.reader(), host)

        val expectedAndroid = listOf(
            2 to Pair(NvSvgAndroidComponent::class.java, 100 to 100),
            3 to Pair(NvCanvasAndroidComponent::class.java, 80 to 80),
            4 to Pair(NvToggleAndroidComponent::class.java, 60 to 32),
            5 to Pair(NvGaugeAndroidComponent::class.java, 80 to 80),
            6 to Pair(NvProgressAndroidComponent::class.java, 100 to 16),
            7 to Pair(NvDateTextAndroidComponent::class.java, 140 to 32),
            8 to Pair(NvChartsAndroidComponent::class.java, 200 to 90),
        )
        for ((idx, spec) in expectedAndroid) {
            val (klass, dims) = spec
            val pv = renderer.viewOf(scene.id(idx)) as NvAndroidPaintView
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
        val chartsTbl = scene.table(NvChartsTables.Chart.KEY, NvChartsTables.Chart.WORDS)
        val host = TestResourceHost()
        host.put(99, NvChartsTables.Chart.PALETTE_RESOURCE_KIND, ByteBuffer.wrap(palBytes))
        kinds.forEachIndexed { i, kind ->
            val node = 2 + i
            scene.node(node, 1, 0f, i * 100f, 200f, 90f)
            chartsTbl.set(node, NvChartsTables.Chart.SPEC, 10 + i)
                .set(node, NvChartsTables.Chart.PALETTE, 99)
                .set(node, NvChartsTables.Chart.TITLE, kind.name)
            scene.primary(node, 0)
            host.put(10 + i, NvChartsTables.Chart.SPEC_RESOURCE_KIND, ByteBuffer.wrap(rawSpecs[i]))
        }

        val compose = NvStandardAndroidComponents.composeRegistry()
        val state = NvSceneState()
        NvSceneCapture.capture(scene.reader(), { id ->
            when {
                id == 99 -> NvResource(NvChartsTables.Chart.PALETTE_RESOURCE_KIND, ByteBuffer.wrap(palBytes))
                id - 10 in kinds.indices -> NvResource(NvChartsTables.Chart.SPEC_RESOURCE_KIND, ByteBuffer.wrap(rawSpecs[id - 10]))
                else -> null
            }
        }, state, compose)

        val context = RuntimeEnvironment.getApplication()
        val renderer = NvSceneRenderer(context, FrameLayout(context), 1f, NvStandardAndroidComponents.androidRegistry())
        renderer.apply(scene.reader(), host)

        kinds.forEachIndexed { i, kind ->
            val plot = ChartLayout.computePlotRect(decoded[i], 200f, 90f, 1f)
            // Android Views
            val pv = renderer.viewOf(scene.id(2 + i)) as NvAndroidPaintView
            val bmp = drawAndroidBitmap(pv, 200, 90)
            assertEquals(bgArgb, bmp.getPixel(1, 1))
            val androidNonBg = ChartTestFixtures.countPlotPixels(bmp, plot, bgArgb, 0)
            val androidS0 = ChartTestFixtures.countPlotPixels(bmp, plot, bgArgb, s0Argb)
            assertTrue("Android $kind non-bg plot pixels ($androidNonBg)", androidNonBg > 40)
            assertTrue("Android $kind series0 pixels ($androidS0)", androidS0 > 20)

            // Jetpack Compose
            val node = state[scene.id(2 + i)]!!
            val comp = compose.componentAtSlot(node.componentSlot) as NvComposePaintComponent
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
