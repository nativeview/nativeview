package io.github.nativeview.datetext.example

import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.view.View
import android.widget.Button
import android.widget.FrameLayout
import android.widget.TextView
import io.github.nativeview.android.NvAndroidPaintView
import io.github.nativeview.host.Xxh64
import io.github.nativeview.host.generated.NvTables
import io.github.nativeview.modules.datetext.DateTextCanvasPainter
import io.github.nativeview.modules.datetext.DateTextModel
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

    private fun countVisiblePixels(bitmap: Bitmap): Int {
        var count = 0
        for (y in 0 until bitmap.height) {
            for (x in 0 until bitmap.width) {
                if (Color.alpha(bitmap.getPixel(x, y)) > 0) count++
            }
        }
        return count
    }

    @Test
    fun launchesRealDateTextViewsAndMatchesDateTextCanvasPainterForPrimaryAndAllCompareCells() {
        val controller = Robolectric.buildActivity(MainActivity::class.java).setup()
        val activity = controller.get()
        try {
            assertTrue("primary view must realize NvAndroidPaintView", activity.stageHost.primaryView() is NvAndroidPaintView)
            for (m in ShowcaseMode.entries) {
                assertTrue(
                    "compare view for ${m.name} must realize NvAndroidPaintView",
                    activity.stageHost.compareView(m) is NvAndroidPaintView,
                )
            }

            val nowS = activity.stageHost.currentClockEpochS
            assertEquals(ShowcaseEpoch.LeapDay2024.epochS, nowS)

            val primaryModel = checkNotNull(activity.stageHost.lastPrimaryModel)
            assertEquals(DateTextModel.Mode.BOUNDED_COUNTDOWN, primaryModel.mode())
            assertEquals("2:30", primaryModel.formatAt(nowS))

            val painter = DateTextCanvasPainter()
            Bitmap.createBitmap(332, 56, Bitmap.Config.ARGB_8888).use { expectedPrimary ->
                assertTrue(
                    painter.draw(
                        Canvas(expectedPrimary),
                        332f,
                        56f,
                        1f,
                        primaryModel.startEpochS(),
                        primaryModel.targetEpochS(),
                        primaryModel.mode(),
                        primaryModel.fallback(),
                        nowS,
                        STAGE_TEXT_COLOR_RGBA,
                        PRIMARY_FONT_SIZE_DP,
                        PRIMARY_FONT_WEIGHT,
                        false,
                        NvTables.Values.TextAlign.LEFT,
                        0f,
                    ),
                )
                activity.stageHost.renderPrimarySnapshot(332, 56).use { actualPrimary ->
                    assertTrue(
                        "primary snapshot must render substantial glyph pixels",
                        countVisiblePixels(actualPrimary) > 80,
                    )
                    assertEquals(
                        "primary NvDateTextAndroidComponent render must match DateTextCanvasPainter",
                        pixelHash(expectedPrimary),
                        pixelHash(actualPrimary),
                    )
                }
            }

            for (m in ShowcaseMode.entries) {
                val cmpModel = checkNotNull(activity.stageHost.lastCompareModels[m])
                assertEquals(m.mode, cmpModel.mode())
                val expectedColor = if (m == activity.config.mode) STAGE_TEXT_COLOR_RGBA else COMPARE_TEXT_COLOR_RGBA
                Bitmap.createBitmap(120, 36, Bitmap.Config.ARGB_8888).use { expectedCmp ->
                    assertTrue(
                        painter.draw(
                            Canvas(expectedCmp),
                            120f,
                            36f,
                            1f,
                            cmpModel.startEpochS(),
                            cmpModel.targetEpochS(),
                            cmpModel.mode(),
                            cmpModel.fallback(),
                            nowS,
                            expectedColor,
                            COMPARE_FONT_SIZE_DP,
                            COMPARE_FONT_WEIGHT,
                            false,
                            NvTables.Values.TextAlign.LEFT,
                            0f,
                        ),
                    )
                    activity.stageHost.renderCompareSnapshot(m, 120, 36).use { actualCmp ->
                        assertTrue(
                            "compare snapshot for ${m.name} must be non-blank",
                            countVisiblePixels(actualCmp) > 20,
                        )
                        assertEquals(
                            "compare NvDateTextAndroidComponent render for ${m.name} must match DateTextCanvasPainter",
                            pixelHash(expectedCmp),
                            pixelHash(actualCmp),
                        )
                    }
                }
            }
        } finally {
            controller.destroy()
        }
    }

    @Test
    fun switchesAllSixModesProducingNonBlankDistinctPixelsAndLiveCompareParity() {
        val controller = Robolectric.buildActivity(MainActivity::class.java).setup()
        val activity = controller.get()
        try {
            // RecentPast (-45m) produces 6 distinct formatted outputs across all 6 modes.
            activity.requireByTag<Button>(ShowcasePreset.RecentPast.tag).performClick()
            val expectedText = mapOf(
                ShowcaseMode.Timer to "45:00",
                ShowcaseMode.BoundedCountdown to "0:00",
                ShowcaseMode.Relative to "45m",
                ShowcaseMode.Offset to "-45m",
                ShowcaseMode.Time to "13:20",
                ShowcaseMode.Date to "2024-02-29",
            )

            // Verify all 6 live comparison strip views simultaneously render distinct non-blank pixels.
            val compareHashes = LinkedHashMap<ShowcaseMode, Long>()
            for (m in ShowcaseMode.entries) {
                val cmpModel = checkNotNull(activity.stageHost.lastCompareModels[m])
                assertEquals(expectedText[m], cmpModel.formatAt(activity.stageHost.currentClockEpochS))
                activity.stageHost.renderCompareSnapshot(m, 120, 36).use { bmp ->
                    assertTrue("compare ${m.name} must paint glyph pixels", countVisiblePixels(bmp) > 20)
                    compareHashes[m] = pixelHash(bmp)
                }
            }
            assertEquals("all 6 comparison views must have distinct pixel hashes", 6, compareHashes.values.toSet().size)

            // Cycle every mode selector button and verify primary display updates distinctly.
            val primaryHashes = LinkedHashMap<ShowcaseMode, Long>()
            for (m in ShowcaseMode.entries) {
                activity.requireByTag<Button>(m.tag).performClick()
                assertEquals(m, activity.config.mode)
                val model = checkNotNull(activity.stageHost.lastPrimaryModel)
                assertEquals(m.mode, model.mode())
                assertEquals(expectedText[m], model.formatAt(activity.stageHost.currentClockEpochS))
                activity.stageHost.renderPrimarySnapshot(332, 56).use { bmp ->
                    assertTrue("primary ${m.name} must paint substantial glyph pixels", countVisiblePixels(bmp) > 60)
                    primaryHashes[m] = pixelHash(bmp)
                }
            }
            assertEquals("all 6 primary modes must produce distinct bitmaps", 6, primaryHashes.values.toSet().size)
        } finally {
            controller.destroy()
        }
    }

    @Test
    fun switchesAllFiveTimestampPresetsIncludingStopwatchAndFallback() {
        val controller = Robolectric.buildActivity(MainActivity::class.java).setup()
        val activity = controller.get()
        try {
            // Timer mode produces 5 distinct outputs across all 5 timestamp presets.
            activity.requireByTag<Button>(ShowcaseMode.Timer.tag).performClick()
            val expectedByPreset = mapOf(
                ShowcasePreset.SoonFuture to "2:30",
                ShowcasePreset.LongFuture to "2:15:00",
                ShowcasePreset.RecentPast to "45:00",
                ShowcasePreset.ElapsedStopwatch to "1:01:05",
                ShowcasePreset.UnsetFallback to "<no deadline>",
            )

            val presetHashes = LinkedHashMap<ShowcasePreset, Long>()
            for (preset in ShowcasePreset.entries) {
                activity.requireByTag<Button>(preset.tag).performClick()
                assertEquals(preset, activity.config.preset)
                val model = checkNotNull(activity.stageHost.lastPrimaryModel)
                assertEquals(expectedByPreset[preset], model.formatAt(activity.stageHost.currentClockEpochS))
                if (preset == ShowcasePreset.UnsetFallback) {
                    assertFalse("UnsetFallback must not be time-varying", model.isTimeVarying())
                    assertEquals("<no deadline>", model.fallback())
                    assertEquals("none", activity.config.primarySpec().iso8601Label())
                }
                activity.stageHost.renderPrimarySnapshot(332, 56).use { bmp ->
                    assertTrue("preset ${preset.name} must paint glyph pixels", countVisiblePixels(bmp) > 60)
                    presetHashes[preset] = pixelHash(bmp)
                }
            }
            assertEquals("all 5 timestamp presets must produce distinct bitmaps", 5, presetHashes.values.toSet().size)
        } finally {
            controller.destroy()
        }
    }

    @Test
    fun switchesAllThreeUtcReferenceEpochsIncludingPre1970NegativeTimestamp() {
        val controller = Robolectric.buildActivity(MainActivity::class.java).setup()
        val activity = controller.get()
        try {
            activity.requireByTag<Button>(ShowcasePreset.RecentPast.tag).performClick()
            activity.requireByTag<Button>(ShowcaseMode.Date.tag).performClick()

            val expectedDates = mapOf(
                ShowcaseEpoch.LeapDay2024 to "2024-02-29",
                ShowcaseEpoch.Solstice2030 to "2030-06-21",
                ShowcaseEpoch.Pre1970 to "1969-12-31",
            )
            val epochHashes = LinkedHashMap<ShowcaseEpoch, Long>()
            for (epoch in ShowcaseEpoch.entries) {
                activity.requireByTag<Button>(epoch.tag).performClick()
                assertEquals(epoch, activity.config.epoch)
                val model = checkNotNull(activity.stageHost.lastPrimaryModel)
                assertEquals(expectedDates[epoch], model.formatAt(activity.stageHost.currentClockEpochS))
                if (epoch == ShowcaseEpoch.Pre1970) {
                    assertTrue("Pre1970 + RecentPast must use negative Unix epoch", model.targetEpochS() < 0L)
                    assertEquals(ShowcaseEpoch.Pre1970.epochS - 2_700L, model.targetEpochS())
                }
                activity.stageHost.renderPrimarySnapshot(332, 56).use { bmp ->
                    assertTrue("epoch ${epoch.name} must paint calendar date pixels", countVisiblePixels(bmp) > 80)
                    epochHashes[epoch] = pixelHash(bmp)
                }
            }
            assertEquals("all 3 UTC epochs must produce distinct calendar date bitmaps", 3, epochHashes.values.toSet().size)

            // Verify UTC Time mode on negative pre-1970 epoch (-2701s -> 23:14) renders distinctly from Date.
            activity.requireByTag<Button>(ShowcaseMode.Time.tag).performClick()
            val timeModel = checkNotNull(activity.stageHost.lastPrimaryModel)
            assertEquals("23:14", timeModel.formatAt(activity.stageHost.currentClockEpochS))
            activity.stageHost.renderPrimarySnapshot(332, 56).use { timeBmp ->
                assertTrue("Pre1970 UTC Time must paint glyph pixels", countVisiblePixels(timeBmp) > 60)
                assertNotEquals(epochHashes[ShowcaseEpoch.Pre1970], pixelHash(timeBmp))
            }
        } finally {
            controller.destroy()
        }
    }

    @Test
    fun nudgesTargetMinusAndPlusSixtySecondsAndResetsExactPixels() {
        val controller = Robolectric.buildActivity(MainActivity::class.java).setup()
        val activity = controller.get()
        try {
            val baseTarget = ShowcaseEpoch.LeapDay2024.epochS + 150L
            assertEquals(baseTarget, activity.stageHost.lastPrimaryModel!!.targetEpochS())
            assertEquals("2:30", activity.stageHost.lastPrimaryModel!!.formatAt(activity.stageHost.currentClockEpochS))
            val initialHash = activity.stageHost.renderPrimarySnapshot(332, 56).use { bmp ->
                assertTrue(countVisiblePixels(bmp) > 80)
                pixelHash(bmp)
            }

            // +60s -> 3:30
            activity.requireByTag<Button>(MainActivity.TAG_BTN_NUDGE_PLUS).performClick()
            assertEquals(60L, activity.config.nudgeS)
            assertEquals(baseTarget + 60L, activity.stageHost.lastPrimaryModel!!.targetEpochS())
            assertEquals("3:30", activity.stageHost.lastPrimaryModel!!.formatAt(activity.stageHost.currentClockEpochS))
            val plusHash = activity.stageHost.renderPrimarySnapshot(332, 56).use { bmp ->
                assertTrue(countVisiblePixels(bmp) > 80)
                pixelHash(bmp)
            }
            assertNotEquals("+60s nudge must mutate rendered pixels", initialHash, plusHash)

            // -60s twice -> 1:30
            val minusBtn = activity.requireByTag<Button>(MainActivity.TAG_BTN_NUDGE_MINUS)
            minusBtn.performClick()
            minusBtn.performClick()
            assertEquals(-60L, activity.config.nudgeS)
            assertEquals(baseTarget - 60L, activity.stageHost.lastPrimaryModel!!.targetEpochS())
            assertEquals("1:30", activity.stageHost.lastPrimaryModel!!.formatAt(activity.stageHost.currentClockEpochS))
            val minusHash = activity.stageHost.renderPrimarySnapshot(332, 56).use { bmp ->
                assertTrue(countVisiblePixels(bmp) > 80)
                pixelHash(bmp)
            }
            assertNotEquals("-60s nudge must differ from initial pixels", initialHash, minusHash)
            assertNotEquals("-60s nudge must differ from +60s pixels", plusHash, minusHash)

            // Reset -> exact original 2:30 pixels restored
            activity.requireByTag<Button>(MainActivity.TAG_BTN_NUDGE_RESET).performClick()
            assertEquals(0L, activity.config.nudgeS)
            assertEquals(baseTarget, activity.stageHost.lastPrimaryModel!!.targetEpochS())
            val resetHash = activity.stageHost.renderPrimarySnapshot(332, 56).use(::pixelHash)
            assertEquals("Reset must restore exact initial pixels", initialHash, resetHash)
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
        first.requireByTag<Button>(ShowcasePreset.RecentPast.tag).performClick()
        first.requireByTag<Button>(ShowcaseEpoch.Pre1970.tag).performClick()
        first.requireByTag<Button>(ShowcaseMode.Offset.tag).performClick()
        first.requireByTag<Button>(MainActivity.TAG_BTN_NUDGE_PLUS).performClick()

        controller.pause().stop()
        controller.restart().start().resume()
        assertEquals(ShowcaseMode.Offset, first.config.mode)
        assertEquals(ShowcasePreset.RecentPast, first.config.preset)
        assertEquals(ShowcaseEpoch.Pre1970, first.config.epoch)
        assertEquals(60L, first.config.nudgeS)

        val firstHash = first.stageHost.renderPrimarySnapshot(332, 56).use(::pixelHash)

        val recreated = controller.recreate()
        val second = recreated.get()
        assertEquals(ShowcaseMode.Offset, second.config.mode)
        assertEquals(ShowcasePreset.RecentPast, second.config.preset)
        assertEquals(ShowcaseEpoch.Pre1970, second.config.epoch)
        assertEquals(60L, second.config.nudgeS)
        assertEquals("-44m", second.stageHost.lastPrimaryModel!!.formatAt(second.stageHost.currentClockEpochS))
        val status = second.requireByTag<TextView>(MainActivity.TAG_STATUS).text.toString()
        assertTrue("restored status must include Offset and -44m: $status", status.contains("Offset") && status.contains("-44m"))

        val secondHash = second.stageHost.renderPrimarySnapshot(332, 56).use { bmp ->
            assertTrue(countVisiblePixels(bmp) > 60)
            pixelHash(bmp)
        }
        assertEquals("recreated activity must render identical pixels", firstHash, secondHash)

        recreated.pause().stop().destroy()
        assertTrue(second.stageHost.isDisposed)
        assertNull(second.stageHost.primaryView())
        for (m in ShowcaseMode.entries) {
            assertNull("compare view for ${m.name} must be cleared on destroy", second.stageHost.compareView(m))
        }
    }

    @Test
    fun stageRootHierarchyRendersAndSnapshotsRestoreViewBounds() {
        val controller = Robolectric.buildActivity(MainActivity::class.java).setup()
        val activity = controller.get()
        try {
            val stageRoot = activity.stageHost.stageRoot
            val w = 360
            val h = 168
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
            assertTrue("stageRoot draw must paint primary and compare date-text views ($paintedPixels)", paintedPixels > 120)

            val primView = checkNotNull(activity.stageHost.primaryView())
            val cmpView = checkNotNull(activity.stageHost.compareView(ShowcaseMode.Date))
            val primBefore = listOf(primView.left, primView.top, primView.right, primView.bottom)
            val cmpBefore = listOf(cmpView.left, cmpView.top, cmpView.right, cmpView.bottom)
            val hashA = activity.stageHost.renderPrimarySnapshot(200, 40).use(::pixelHash)
            val hashB = activity.stageHost.renderCompareSnapshot(ShowcaseMode.Date, 100, 24).use(::pixelHash)
            assertNotEquals(hashA, hashB)
            assertEquals("primary snapshot must restore prior layout bounds", primBefore, listOf(primView.left, primView.top, primView.right, primView.bottom))
            assertEquals("compare snapshot must restore prior layout bounds", cmpBefore, listOf(cmpView.left, cmpView.top, cmpView.right, cmpView.bottom))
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
