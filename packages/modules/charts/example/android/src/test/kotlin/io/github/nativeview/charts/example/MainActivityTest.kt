package io.github.nativeview.charts.example

import android.graphics.Bitmap
import android.graphics.Canvas
import android.view.View
import android.widget.Button
import android.widget.FrameLayout
import android.widget.TextView
import io.github.nativeview.android.NvAndroidPaintView
import io.github.nativeview.host.Rgba
import io.github.nativeview.host.Xxh64
import io.github.nativeview.modules.charts.ChartLayout
import io.github.nativeview.modules.charts.ChartModel
import io.github.nativeview.modules.charts.ChartPainter
import java.nio.ByteBuffer
import java.nio.ByteOrder
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class MainActivityTest {

    private fun <T : View> MainActivity.requireByTag(tag: String): T {
        val root = findViewById<View>(android.R.id.content)
        val found = root.findViewWithTag<T>(tag)
        assertNotNull("Expected view with tag '$tag'", found)
        return found
    }

    private inline fun <R> Bitmap.use(block: (Bitmap) -> R): R =
        try {
            block(this)
        } finally {
            recycle()
        }

    private fun pixelHash(bitmap: Bitmap): Long {
        val pixels = IntArray(bitmap.width * bitmap.height)
        bitmap.getPixels(pixels, 0, bitmap.width, 0, 0, bitmap.width, bitmap.height)
        val buf = ByteBuffer.allocate(pixels.size * 4).order(ByteOrder.LITTLE_ENDIAN)
        for (px in pixels) buf.putInt(px)
        return Xxh64.hash(buf.array(), 0, buf.capacity(), 0L)
    }

    private fun countNonBackgroundInPlot(bitmap: Bitmap, spec: ChartModel.Spec, bgArgb: Int): Int {
        val plot = ChartLayout.computePlotRect(spec, bitmap.width.toFloat(), bitmap.height.toFloat(), 1f)
        val x0 = plot.x.toInt().coerceAtLeast(0)
        val y0 = plot.y.toInt().coerceAtLeast(0)
        val x1 = kotlin.math.ceil(plot.right().toDouble()).toInt().coerceAtMost(bitmap.width)
        val y1 = kotlin.math.ceil(plot.bottom().toDouble()).toInt().coerceAtMost(bitmap.height)
        var count = 0
        for (y in y0 until y1) {
            for (x in x0 until x1) {
                if (bitmap.getPixel(x, y) != bgArgb) count++
            }
        }
        return count
    }

    @Test
    fun launchesRealChartsComponentWithValidSpecAndMatchesChartPainter() {
        val controller = Robolectric.buildActivity(MainActivity::class.java).setup()
        val activity = controller.get()
        try {
            val view = activity.stageHost.chartView()
            assertTrue("nv.chart must realize NvAndroidPaintView", view is NvAndroidPaintView)

            val decodedSpec = ChartModel.Spec.decode(activity.stageHost.lastSpecBytes)
            assertNotNull("encoded chart spec must decode cleanly", decodedSpec)
            assertEquals(ChartModel.Kind.LINE, decodedSpec!!.kind)

            val decodedPalette = ChartModel.Palette.decode(activity.stageHost.lastPaletteBytes)
            assertNotNull("encoded chart palette must decode cleanly", decodedPalette)

            activity.stageHost.renderSnapshot(360, 220).use { stageBmp ->
                Bitmap.createBitmap(360, 220, Bitmap.Config.ARGB_8888).use { painterBmp ->
                    val painter = ChartPainter()
                    assertTrue(
                        painter.draw(
                            Canvas(painterBmp),
                            ChartModel(decodedSpec, decodedPalette, ShowcaseKind.Line.title, ShowcaseKind.Line.title),
                            360f,
                            220f,
                            1f,
                        ),
                    )
                    assertEquals("NvChartsAndroidComponent render must match ChartPainter", pixelHash(painterBmp), pixelHash(stageBmp))
                }
            }
        } finally {
            controller.destroy()
        }
    }

    @Test
    fun rendersAllSevenChartKindsWithDistinctNonEmptyPixels() {
        val controller = Robolectric.buildActivity(MainActivity::class.java).setup()
        val activity = controller.get()
        try {
            val bgArgb = Rgba.toArgb(ShowcasePalette.Dark.toChartPalette().bg)
            val hashes = LinkedHashMap<ShowcaseKind, Long>()

            for (kind in ShowcaseKind.entries) {
                activity.requireByTag<Button>(kind.tag).performClick()
                assertEquals(kind, activity.config.kind)

                val decoded = ChartModel.Spec.decode(activity.stageHost.lastSpecBytes)
                assertNotNull("spec must decode for ${kind.name}", decoded)
                assertEquals(kind.chartKind, decoded!!.kind)

                val status = activity.requireByTag<TextView>(MainActivity.TAG_STATUS).text.toString()
                assertTrue("status must report ${kind.label}: $status", status.contains("Kind: ${kind.label}"))
                assertEquals(kind.title, activity.requireByTag<TextView>(MainActivity.TAG_CHART_TITLE).text.toString())

                activity.stageHost.renderSnapshot(360, 220).use { bmp ->
                    assertEquals("background pixel must match Dark palette for ${kind.name}", bgArgb, bmp.getPixel(16, 2))
                    val nonBg = countNonBackgroundInPlot(bmp, decoded, bgArgb)
                    assertTrue("kind ${kind.name} must draw plot pixels (got $nonBg)", nonBg > 120)
                    hashes[kind] = pixelHash(bmp)
                }
            }

            assertEquals(
                "all ${ShowcaseKind.entries.size} chart kinds must render distinct bitmaps",
                ShowcaseKind.entries.size,
                hashes.values.toSet().size,
            )
        } finally {
            controller.destroy()
        }
    }

    @Test
    fun linearVsLog10ChangesCartesianPixelsAndDisablesToggleOnNonCartesianKinds() {
        val controller = Robolectric.buildActivity(MainActivity::class.java).setup()
        val activity = controller.get()
        try {
            val scaleBtn = activity.requireByTag<Button>(MainActivity.TAG_BTN_SCALE)

            for (kind in listOf(ShowcaseKind.Line, ShowcaseKind.Area, ShowcaseKind.Bar, ShowcaseKind.StackedBar)) {
                activity.requireByTag<Button>(kind.tag).performClick()
                assertTrue("scale toggle must be enabled on ${kind.name}", scaleBtn.isEnabled)
                if (activity.config.yScale != ShowcaseScale.Linear) {
                    scaleBtn.performClick()
                }
                assertEquals(ShowcaseScale.Linear, activity.config.yScale)
                val linearHash = activity.stageHost.renderSnapshot(360, 220).use(::pixelHash)

                scaleBtn.performClick()
                assertEquals(ShowcaseScale.Log10, activity.config.yScale)
                assertEquals(ChartModel.AxisScale.LOG10, ChartModel.Spec.decode(activity.stageHost.lastSpecBytes)!!.yScale)
                val logHash = activity.stageHost.renderSnapshot(360, 220).use(::pixelHash)

                assertNotEquals("${kind.name}: Log10 must produce different rendered pixels from Linear", linearHash, logHash)
            }

            for (kind in listOf(ShowcaseKind.Sparkline, ShowcaseKind.Treemap, ShowcaseKind.Heatmap)) {
                activity.requireByTag<Button>(kind.tag).performClick()
                assertFalse("scale toggle must be disabled on ${kind.name}", scaleBtn.isEnabled)
                assertEquals("Y-Axis: N/A", scaleBtn.text.toString())
                val status = activity.requireByTag<TextView>(MainActivity.TAG_STATUS).text.toString()
                assertTrue("status reports N/A scale for ${kind.name}: $status", status.contains("Scale: N/A"))

                val scaleBefore = activity.config.yScale
                scaleBtn.performClick()
                assertEquals("disabled scale button must ignore clicks on ${kind.name}", scaleBefore, activity.config.yScale)
            }
        } finally {
            controller.destroy()
        }
    }

    @Test
    fun paletteSwitchesUpdateRenderedColorsWithoutRebuildingSpec() {
        val controller = Robolectric.buildActivity(MainActivity::class.java).setup()
        val activity = controller.get()
        try {
            val specBuildsBefore = activity.stageHost.specBuildCount
            val decoded = ChartModel.Spec.decode(activity.stageHost.lastSpecBytes)
            assertNotNull("encoded chart spec must decode cleanly", decoded)
            val expectedPaletteUpdates = mapOf(
                ShowcasePalette.Dark to 1,
                ShowcasePalette.Light to 2,
                ShowcasePalette.Ocean to 3,
            )
            val paletteHashes = LinkedHashMap<ShowcasePalette, Long>()

            for (palette in ShowcasePalette.entries) {
                activity.requireByTag<Button>(palette.tag).performClick()
                assertEquals(palette, activity.config.palette)
                assertEquals(
                    "palette switch must not rebuild ChartSpec",
                    specBuildsBefore,
                    activity.stageHost.specBuildCount,
                )
                assertEquals(
                    "paletteUpdateCount must match for ${palette.name}",
                    expectedPaletteUpdates[palette],
                    activity.stageHost.paletteUpdateCount,
                )

                activity.stageHost.renderSnapshot(360, 220).use { bmp ->
                    val expectedBg = Rgba.toArgb(palette.toChartPalette().bg)
                    assertEquals("background pixel must match ${palette.name} palette", expectedBg, bmp.getPixel(16, 2))
                    val nonBg = countNonBackgroundInPlot(bmp, decoded!!, expectedBg)
                    assertTrue("palette ${palette.name} must draw plot pixels (got $nonBg)", nonBg > 120)
                    paletteHashes[palette] = pixelHash(bmp)
                }
            }

            assertEquals("Dark, Light, and Ocean palettes must render distinct bitmaps", 3, paletteHashes.values.toSet().size)
        } finally {
            controller.destroy()
        }
    }

    @Test
    fun liveDatasetUpdateAndResetChangeAndRestoreRenderedPixels() {
        val controller = Robolectric.buildActivity(MainActivity::class.java).setup()
        val activity = controller.get()
        try {
            val updateBtn = activity.requireByTag<Button>(MainActivity.TAG_BTN_UPDATE_DATA)
            val resetBtn = activity.requireByTag<Button>(MainActivity.TAG_BTN_RESET_DATA)

            for (kind in listOf(ShowcaseKind.Line, ShowcaseKind.Treemap, ShowcaseKind.Heatmap)) {
                activity.requireByTag<Button>(kind.tag).performClick()
                resetBtn.performClick()
                assertEquals(0, activity.config.revision)
                val rev0Hash = activity.stageHost.renderSnapshot(360, 220).use(::pixelHash)

                updateBtn.performClick()
                assertEquals(1, activity.config.revision)
                val rev1Hash = activity.stageHost.renderSnapshot(360, 220).use(::pixelHash)
                assertNotEquals("${kind.name}: Update Data must change rendered pixels", rev0Hash, rev1Hash)

                updateBtn.performClick()
                assertEquals(2, activity.config.revision)
                val rev2Hash = activity.stageHost.renderSnapshot(360, 220).use(::pixelHash)
                assertNotEquals("${kind.name}: second Update Data must change rendered pixels", rev1Hash, rev2Hash)

                resetBtn.performClick()
                assertEquals(0, activity.config.revision)
                val restoredHash = activity.stageHost.renderSnapshot(360, 220).use(::pixelHash)
                assertEquals("${kind.name}: Reset Data must restore revision 0 pixels", rev0Hash, restoredHash)
            }
        } finally {
            controller.destroy()
        }
    }

    @Test
    fun activityLifecycleStartStopRecreateAndDestroyWorkCleanly() {
        val controller = Robolectric.buildActivity(MainActivity::class.java)
            .create()
            .start()
            .resume()
        val first = controller.get()
        first.requireByTag<Button>(ShowcaseKind.StackedBar.tag).performClick()
        first.requireByTag<Button>(MainActivity.TAG_BTN_SCALE).performClick()
        first.requireByTag<Button>(ShowcasePalette.Ocean.tag).performClick()
        first.requireByTag<Button>(MainActivity.TAG_BTN_UPDATE_DATA).performClick()

        controller.pause().stop()
        controller.restart().start().resume()
        assertEquals(ShowcaseKind.StackedBar, first.config.kind)
        assertEquals(ShowcaseScale.Log10, first.config.yScale)
        assertEquals(ShowcasePalette.Ocean, first.config.palette)
        assertEquals(1, first.config.revision)

        val recreated = controller.recreate()
        val second = recreated.get()
        assertEquals(ShowcaseKind.StackedBar, second.config.kind)
        assertEquals(ShowcaseScale.Log10, second.config.yScale)
        assertEquals(ShowcasePalette.Ocean, second.config.palette)
        assertEquals(1, second.config.revision)
        second.stageHost.renderSnapshot(360, 220).use { bmp ->
            assertEquals(Rgba.toArgb(ShowcasePalette.Ocean.toChartPalette().bg), bmp.getPixel(16, 2))
        }

        recreated.pause().stop().destroy()
        assertTrue(second.stageHost.isDisposed)
        assertNull(second.stageHost.chartView())
    }

    @Test
    fun stageRootHierarchyRendersAndSnapshotRestoresViewBounds() {
        val controller = Robolectric.buildActivity(MainActivity::class.java).setup()
        val activity = controller.get()
        try {
            val stageRoot = activity.stageHost.stageRoot
            val w = 360
            val h = 220
            stageRoot.measure(
                View.MeasureSpec.makeMeasureSpec(w, View.MeasureSpec.EXACTLY),
                View.MeasureSpec.makeMeasureSpec(h, View.MeasureSpec.EXACTLY),
            )
            stageRoot.layout(0, 0, w, h)
            val decoded = ChartModel.Spec.decode(activity.stageHost.lastSpecBytes)!!
            val bgArgb = Rgba.toArgb(ShowcasePalette.Dark.toChartPalette().bg)
            Bitmap.createBitmap(w, h, Bitmap.Config.ARGB_8888).use { stageBmp ->
                stageRoot.draw(Canvas(stageBmp))
                assertTrue(
                    "stageRoot draw must render chart pixels",
                    countNonBackgroundInPlot(stageBmp, decoded, bgArgb) > 120,
                )
            }

            val chartView = checkNotNull(activity.stageHost.chartView())
            val beforeBounds = listOf(chartView.left, chartView.top, chartView.right, chartView.bottom)
            activity.stageHost.renderSnapshot(120, 80).use {}
            val afterBounds = listOf(chartView.left, chartView.top, chartView.right, chartView.bottom)
            assertEquals("renderSnapshot must restore prior view layout bounds", beforeBounds, afterBounds)
        } finally {
            controller.destroy()
        }
    }

    @Test
    fun stageHostSanitizesNonPositiveAndNonFiniteDensity() {
        val controller = Robolectric.buildActivity(MainActivity::class.java).setup()
        val activity = controller.get()
        try {
            for (bad in floatArrayOf(0f, -2f, Float.NaN, Float.POSITIVE_INFINITY, Float.NEGATIVE_INFINITY)) {
                val host = StageHost(activity, FrameLayout(activity), bad)
                try {
                    assertEquals("invalid density $bad must default to 1f", 1f, host.density, 0f)
                } finally {
                    host.dispose()
                }
            }
            val valid = StageHost(activity, FrameLayout(activity), 2.5f)
            try {
                assertEquals(2.5f, valid.density, 0f)
            } finally {
                valid.dispose()
            }
        } finally {
            controller.destroy()
        }
    }
}
