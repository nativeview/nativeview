package io.github.nativeview.gauge.example

import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.view.View
import android.widget.Button
import android.widget.FrameLayout
import android.widget.TextView
import io.github.nativeview.android.NvAndroidPaintView
import io.github.nativeview.host.Rgba
import io.github.nativeview.host.Xxh64
import io.github.nativeview.modules.gauge.GaugeCanvasPainter
import io.github.nativeview.modules.gauge.GaugeModel
import java.nio.ByteBuffer
import java.nio.ByteOrder
import kotlin.math.abs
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

    private fun countOpaqueFillPixels(bitmap: Bitmap, expectedArgb: Int): Int {
        var count = 0
        for (y in 0 until bitmap.height) {
            for (x in 0 until bitmap.width) {
                if (bitmap.getPixel(x, y) == expectedArgb) count++
            }
        }
        return count
    }

    @Test
    fun launchesRealGaugePaintViewsAndMatchesGaugeCanvasPainter() {
        val controller = Robolectric.buildActivity(MainActivity::class.java).setup()
        val activity = controller.get()
        try {
            assertTrue("circular gauge must realize NvAndroidPaintView", activity.stageHost.circularView() is NvAndroidPaintView)
            assertTrue("linear gauge must realize NvAndroidPaintView", activity.stageHost.linearView() is NvAndroidPaintView)

            val circModel = checkNotNull(activity.stageHost.lastCircularModel)
            val linModel = checkNotNull(activity.stageHost.lastLinearModel)
            assertEquals(GaugeModel.Style.CIRCULAR, circModel.style())
            assertEquals(GaugeModel.Style.LINEAR, linModel.style())
            assertEquals(0.5f, circModel.normalizedFraction(), 1e-6f)
            assertEquals("50%", circModel.valueText())

            val painter = GaugeCanvasPainter()
            Bitmap.createBitmap(120, 120, Bitmap.Config.ARGB_8888).use { expectedCirc ->
                assertTrue(
                    painter.draw(
                        Canvas(expectedCirc),
                        120f,
                        120f,
                        1f,
                        circModel.normalizedFraction(),
                        true,
                        circModel.valueText(),
                        circModel.hasTint(),
                        circModel.tintRgba(),
                        INHERITED_TEXT_COLOR_RGBA,
                    ),
                )
                activity.stageHost.renderCircularSnapshot(120, 120).use { actualCirc ->
                    assertEquals("circular NvGaugeAndroidComponent render must match GaugeCanvasPainter", pixelHash(expectedCirc), pixelHash(actualCirc))
                }
            }

            Bitmap.createBitmap(200, 24, Bitmap.Config.ARGB_8888).use { expectedLin ->
                assertTrue(
                    painter.draw(
                        Canvas(expectedLin),
                        200f,
                        24f,
                        1f,
                        linModel.normalizedFraction(),
                        false,
                        linModel.valueText(),
                        linModel.hasTint(),
                        linModel.tintRgba(),
                        INHERITED_TEXT_COLOR_RGBA,
                    ),
                )
                activity.stageHost.renderLinearSnapshot(200, 24).use { actualLin ->
                    assertEquals("linear NvGaugeAndroidComponent render must match GaugeCanvasPainter", pixelHash(expectedLin), pixelHash(actualLin))
                }
            }
        } finally {
            controller.destroy()
        }
    }

    @Test
    fun verifiesLinearAndCircularFillAndTrackPixelsAcrossZeroFiftyAndHundredPercent() {
        val controller = Robolectric.buildActivity(MainActivity::class.java).setup()
        val activity = controller.get()
        try {
            val oceanArgb = Rgba.toArgb(ShowcaseTint.Ocean.effectiveRgba)

            // 0%: track only, zero opaque fill pixels on both linear and circular arcs.
            activity.requireByTag<Button>(ShowcaseStep.P0.tag).performClick()
            activity.stageHost.renderLinearSnapshot(200, 24).use { lin0 ->
                assertEquals("0% linear left pixel must be track (alpha=51)", 51, Color.alpha(lin0.getPixel(20, 12)))
                assertEquals("0% linear center pixel must be track (alpha=51)", 51, Color.alpha(lin0.getPixel(100, 12)))
                assertEquals("0% linear right pixel must be track (alpha=51)", 51, Color.alpha(lin0.getPixel(180, 12)))
                assertEquals("0% linear must have zero opaque fill pixels", 0, countOpaqueFillPixels(lin0, oceanArgb))
            }

            activity.stageHost.renderCircularSnapshot(120, 120).use { circ0 ->
                // 3 o'clock (114, 60) and 9 o'clock (6, 60) are track at 0%.
                assertEquals("0% circular 3-o'clock must be track", 51, Color.alpha(circ0.getPixel(114, 60)))
                assertEquals("0% circular 9-o'clock must be track", 51, Color.alpha(circ0.getPixel(6, 60)))
                assertEquals("0% circular must have zero opaque arc fill pixels", 0, countOpaqueFillPixels(circ0, oceanArgb))
            }

            // 50%: left half filled / right half track on linear; 3-o'clock filled / 9-o'clock track on circular.
            activity.requireByTag<Button>(ShowcaseStep.P50.tag).performClick()
            activity.stageHost.renderLinearSnapshot(200, 24).use { lin50 ->
                assertEquals("50% linear left pixel must be opaque ocean fill", oceanArgb, lin50.getPixel(50, 12))
                assertEquals("50% linear right pixel must remain track (alpha=51)", 51, Color.alpha(lin50.getPixel(150, 12)))
            }

            val circ50Fill = activity.stageHost.renderCircularSnapshot(120, 120).use { circ50 ->
                assertEquals("50% circular 3-o'clock must be opaque ocean fill", oceanArgb, circ50.getPixel(114, 60))
                assertEquals("50% circular 9-o'clock must remain track (alpha=51)", 51, Color.alpha(circ50.getPixel(6, 60)))
                countOpaqueFillPixels(circ50, oceanArgb)
            }
            assertTrue("50% circular must paint substantial arc pixels ($circ50Fill)", circ50Fill > 800)

            // 100%: entire linear bar and both 3-o'clock and 9-o'clock on circular arc filled.
            activity.requireByTag<Button>(ShowcaseStep.P100.tag).performClick()
            activity.stageHost.renderLinearSnapshot(200, 24).use { lin100 ->
                assertEquals("100% linear left pixel must be opaque fill", oceanArgb, lin100.getPixel(20, 12))
                assertEquals("100% linear right pixel must be opaque fill", oceanArgb, lin100.getPixel(180, 12))
            }

            val circ100Fill = activity.stageHost.renderCircularSnapshot(120, 120).use { circ100 ->
                assertEquals("100% circular 3-o'clock must be opaque fill", oceanArgb, circ100.getPixel(114, 60))
                assertEquals("100% circular 9-o'clock must be opaque fill", oceanArgb, circ100.getPixel(6, 60))
                countOpaqueFillPixels(circ100, oceanArgb)
            }
            assertTrue("100% circular fill ($circ100Fill) must exceed 50% fill ($circ50Fill)", circ100Fill > circ50Fill * 1.5)
        } finally {
            controller.destroy()
        }
    }

    @Test
    fun switchesCapacityStylesAndCustomNegativeToPositiveThermalRange() {
        val controller = Robolectric.buildActivity(MainActivity::class.java).setup()
        val activity = controller.get()
        try {
            // Toggle Capacity style -> CIRCULAR_CAPACITY + LINEAR_CAPACITY.
            val styleBtn = activity.requireByTag<Button>(MainActivity.TAG_BTN_STYLE)
            assertFalse(activity.config.capacityStyle)
            styleBtn.performClick()
            assertTrue(activity.config.capacityStyle)
            assertEquals(GaugeModel.Style.CIRCULAR_CAPACITY, activity.stageHost.lastCircularModel!!.style())
            assertEquals(GaugeModel.Style.LINEAR_CAPACITY, activity.stageHost.lastLinearModel!!.style())
            assertTrue(activity.stageHost.lastCircularModel!!.style().isCapacity())
            assertTrue(activity.stageHost.lastLinearModel!!.style().isCapacity())
            val oceanArgb = Rgba.toArgb(ShowcaseTint.Ocean.effectiveRgba)
            assertEquals(oceanArgb, activity.stageHost.renderLinearSnapshot(200, 24).use { it.getPixel(50, 12) })
            assertEquals(oceanArgb, activity.stageHost.renderCircularSnapshot(120, 120).use { it.getPixel(114, 60) })

            // Toggle range to -20..120°C and verify bounds, normalized fraction, value_text, and pixels.
            val rangeBtn = activity.requireByTag<Button>(MainActivity.TAG_BTN_RANGE)
            rangeBtn.performClick()
            assertEquals(ShowcaseRange.Thermal, activity.config.range)

            // At 50% of -20..120 -> 50°C, fraction = 0.5.
            val midModel = activity.stageHost.lastCircularModel!!
            assertEquals(-20f, midModel.min(), 1e-6f)
            assertEquals(120f, midModel.max(), 1e-6f)
            assertEquals(50f, midModel.value(), 1e-6f)
            assertEquals(0.5f, midModel.normalizedFraction(), 1e-6f)
            assertEquals("50\u00B0C", midModel.valueText())
            assertEquals("Core Temperature", midModel.label())

            // At 0% of -20..120 -> -20°C, fraction = 0.0 -> track only.
            activity.requireByTag<Button>(ShowcaseStep.P0.tag).performClick()
            assertEquals(-20f, activity.stageHost.lastLinearModel!!.value(), 1e-6f)
            assertEquals(0f, activity.stageHost.lastLinearModel!!.normalizedFraction(), 1e-6f)
            assertEquals("-20\u00B0C", activity.stageHost.lastCircularModel!!.valueText())
            assertEquals(0, activity.stageHost.renderLinearSnapshot(200, 24).use { countOpaqueFillPixels(it, oceanArgb) })

            // At 100% of -20..120 -> 120°C, fraction = 1.0 -> fully filled.
            activity.requireByTag<Button>(ShowcaseStep.P100.tag).performClick()
            assertEquals(120f, activity.stageHost.lastLinearModel!!.value(), 1e-6f)
            assertEquals(1f, activity.stageHost.lastLinearModel!!.normalizedFraction(), 1e-6f)
            assertEquals("120\u00B0C", activity.stageHost.lastCircularModel!!.valueText())
            assertEquals(oceanArgb, activity.stageHost.renderLinearSnapshot(200, 24).use { it.getPixel(180, 12) })

            val status = activity.requireByTag<TextView>(MainActivity.TAG_STATUS).text.toString()
            assertTrue("status reports thermal bounds and capacity style: $status", status.contains("-20..120") && status.contains("CIRCULAR_CAPACITY"))
        } finally {
            controller.destroy()
        }
    }

    @Test
    fun switchesExplicitAndInheritedTintsUpdatingFillAndTrackPixels() {
        val controller = Robolectric.buildActivity(MainActivity::class.java).setup()
        val activity = controller.get()
        try {
            val linHashes = LinkedHashMap<ShowcaseTint, Long>()
            val circHashes = LinkedHashMap<ShowcaseTint, Long>()

            for (tint in ShowcaseTint.entries) {
                activity.requireByTag<Button>(tint.tag).performClick()
                assertEquals(tint, activity.config.tint)

                val model = activity.stageHost.lastLinearModel!!
                assertEquals(tint != ShowcaseTint.Inherited, model.hasTint())
                if (tint == ShowcaseTint.Inherited) {
                    assertEquals(0, model.tintRgba())
                } else {
                    assertEquals(tint.packedRgba!!, model.tintRgba())
                }

                val expectedArgb = Rgba.toArgb(tint.effectiveRgba)
                activity.stageHost.renderLinearSnapshot(200, 24).use { linBmp ->
                    assertEquals("linear fill pixel must match ${tint.name}", expectedArgb, linBmp.getPixel(50, 12))
                    val linTrackPx = linBmp.getPixel(150, 12)
                    assertEquals("linear track alpha must be 51 for ${tint.name}", 51, Color.alpha(linTrackPx))
                    // Premultiplied ARGB_8888 unpremultiplication at alpha=51 quantizes RGB by up to ceil(255 / 102) = 3.
                    assertTrue(
                        "linear track RGB must match ${tint.name} within premultiply rounding: " +
                            "got (${Color.red(linTrackPx)},${Color.green(linTrackPx)},${Color.blue(linTrackPx)}) vs " +
                            "(${Color.red(expectedArgb)},${Color.green(expectedArgb)},${Color.blue(expectedArgb)})",
                        abs(Color.red(linTrackPx) - Color.red(expectedArgb)) <= 3 &&
                            abs(Color.green(linTrackPx) - Color.green(expectedArgb)) <= 3 &&
                            abs(Color.blue(linTrackPx) - Color.blue(expectedArgb)) <= 3,
                    )
                    linHashes[tint] = pixelHash(linBmp)
                }

                activity.stageHost.renderCircularSnapshot(120, 120).use { circBmp ->
                    assertEquals("circular arc fill pixel must match ${tint.name}", expectedArgb, circBmp.getPixel(114, 60))
                    circHashes[tint] = pixelHash(circBmp)
                }
            }

            assertEquals("all 4 tints must produce distinct linear bitmaps", 4, linHashes.values.toSet().size)
            assertEquals("all 4 tints must produce distinct circular bitmaps", 4, circHashes.values.toSet().size)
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
        first.requireByTag<Button>(ShowcaseStep.P75.tag).performClick()
        first.requireByTag<Button>(MainActivity.TAG_BTN_RANGE).performClick()
        first.requireByTag<Button>(MainActivity.TAG_BTN_STYLE).performClick()
        first.requireByTag<Button>(ShowcaseTint.Inherited.tag).performClick()

        controller.pause().stop()
        controller.restart().start().resume()
        assertEquals(ShowcaseStep.P75, first.config.step)
        assertEquals(ShowcaseRange.Thermal, first.config.range)
        assertTrue(first.config.capacityStyle)
        assertEquals(ShowcaseTint.Inherited, first.config.tint)

        val recreated = controller.recreate()
        val second = recreated.get()
        assertEquals(ShowcaseStep.P75, second.config.step)
        assertEquals(ShowcaseRange.Thermal, second.config.range)
        assertTrue(second.config.capacityStyle)
        assertEquals(ShowcaseTint.Inherited, second.config.tint)

        val goldArgb = Rgba.toArgb(INHERITED_TEXT_COLOR_RGBA)
        second.stageHost.renderLinearSnapshot(200, 24).use { linBmp ->
            assertEquals(goldArgb, linBmp.getPixel(120, 12))
            assertEquals(51, Color.alpha(linBmp.getPixel(180, 12)))
        }

        recreated.pause().stop().destroy()
        assertTrue(second.stageHost.isDisposed)
        assertNull(second.stageHost.circularView())
        assertNull(second.stageHost.linearView())
    }

    @Test
    fun stageRootHierarchyRendersAndSnapshotsRestoreViewBounds() {
        val controller = Robolectric.buildActivity(MainActivity::class.java).setup()
        val activity = controller.get()
        try {
            val stageRoot = activity.stageHost.stageRoot
            val w = 360
            val h = 160
            stageRoot.measure(
                View.MeasureSpec.makeMeasureSpec(w, View.MeasureSpec.EXACTLY),
                View.MeasureSpec.makeMeasureSpec(h, View.MeasureSpec.EXACTLY),
            )
            stageRoot.layout(0, 0, w, h)
            val stageBg = Color.parseColor("#0F172A")
            var paintedPixels = 0
            Bitmap.createBitmap(w, h, Bitmap.Config.ARGB_8888).use { stageBmp ->
                stageRoot.draw(Canvas(stageBmp))
                for (y in 0 until h step 2) {
                    for (x in 0 until w step 2) {
                        if (stageBmp.getPixel(x, y) != stageBg) paintedPixels++
                    }
                }
            }
            assertTrue("stageRoot draw must paint both gauges ($paintedPixels)", paintedPixels > 300)

            val circView = checkNotNull(activity.stageHost.circularView())
            val linView = checkNotNull(activity.stageHost.linearView())
            val circBefore = listOf(circView.left, circView.top, circView.right, circView.bottom)
            val linBefore = listOf(linView.left, linView.top, linView.right, linView.bottom)
            val hashA = activity.stageHost.renderCircularSnapshot(80, 80).use(::pixelHash)
            val hashB = activity.stageHost.renderLinearSnapshot(100, 16).use(::pixelHash)
            assertNotEquals(hashA, hashB)
            assertEquals("circular snapshot must restore prior layout bounds", circBefore, listOf(circView.left, circView.top, circView.right, circView.bottom))
            assertEquals("linear snapshot must restore prior layout bounds", linBefore, listOf(linView.left, linView.top, linView.right, linView.bottom))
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
