package io.github.nativeview.mediafit.example

import android.graphics.Bitmap
import android.graphics.Canvas
import android.view.View
import android.view.ViewGroup
import io.github.nativeview.mediafit.MediaFitPlacement
import io.github.nativeview.mediafit.generated.NvMediaFitValues
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNotSame
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class MainActivityTest {
    private fun captureStagePixels(activity: MainActivity): IntArray {
        val stage = activity.stageView
        val w = activity.state.container.width
        val h = activity.state.container.height
        stage.measure(
            View.MeasureSpec.makeMeasureSpec(w, View.MeasureSpec.EXACTLY),
            View.MeasureSpec.makeMeasureSpec(h, View.MeasureSpec.EXACTLY),
        )
        stage.layout(0, 0, w, h)
        val bmp = Bitmap.createBitmap(w, h, Bitmap.Config.ARGB_8888)
        try {
            stage.draw(Canvas(bmp))
            val pixels = IntArray(w * h)
            bmp.getPixels(pixels, 0, w, 0, 0, w, h)
            return pixels
        } finally {
            bmp.recycle()
        }
    }

    private fun countDifferingPixels(a: IntArray, b: IntArray): Int {
        assertEquals(a.size, b.size)
        var diff = 0
        for (i in a.indices) {
            if (a[i] != b[i]) diff++
        }
        return diff
    }

    @Test
    @GraphicsMode(GraphicsMode.Mode.NATIVE)
    fun activityRendersCalibrationStageExercisesAllModesMaxEdgeScaleDownAndCleansUpOnDestroy() {
        val controller = Robolectric.buildActivity(MainActivity::class.java).setup()
        val activity = controller.get()

        // 1. Initial launch (640x360 -> 340x192 minifying under Auto) resolves to TRILINEAR with
        //    mipmap enabled and draws non-uniform quadrant calibration pixels onto the stage.
        assertEquals(MediaFitPlacement.ResolvedSampling.TRILINEAR, activity.evaluation.resolvedSampling)
        assertTrue("default minifying launch must enable filterBitmap", activity.stageView.isFilterBitmapEnabled)
        val initialPixels = captureStagePixels(activity)
        val distinctInitial = HashSet<Int>()
        for (px in initialPixels) distinctInitial.add(px)
        assertTrue(
            "initial stage render must paint non-uniform calibration pixels (found ${distinctInitial.size})",
            distinctInitial.size >= 6,
        )
        val initialBmp = checkNotNull(activity.stageView.ownedBitmapForTest())
        assertEquals(640, initialBmp.width)
        assertEquals(360, initialBmp.height)
        assertFalse(initialBmp.isRecycled)
        assertTrue("default TRILINEAR draw must enable bitmap mipmaps", initialBmp.hasMipMap())

        // 2. Cycle through all 5 ImageFit modes via interactive buttons and verify telemetry + placement.
        for (fit in FitPreset.entries) {
            assertTrue("fit button $fit must be clickable", activity.fitButtons[fit]!!.performClick())
            assertEquals(fit, activity.state.fit)
            val p = checkNotNull(activity.evaluation.placement) { "placement for $fit must be non-null" }
            assertTrue("dstW > 0 for $fit", p.dstW > 0f)
            assertTrue("dstH > 0 for $fit", p.dstH > 0f)
            assertTrue(
                "summary must show active fit $fit",
                activity.summaryText.text.toString().contains("fit=${fit.label}(${fit.value})"),
            )
            val modePixels = captureStagePixels(activity)
            val distinct = HashSet<Int>()
            for (px in modePixels) distinct.add(px)
            assertTrue("fit $fit must draw multiple distinct colors", distinct.size >= 4)
        }

        // 3. Rendered pixels must visually differ across Cover, Contain, Fill, and None on Square 220x220.
        activity.sourceButtons[SourcePreset.Landscape16x9]!!.performClick()
        activity.containerButtons[ContainerPreset.Square]!!.performClick()
        activity.maxEdgeButtons[MaxEdgePreset.Full]!!.performClick()

        activity.fitButtons[FitPreset.Cover]!!.performClick()
        val coverPixels = captureStagePixels(activity)
        activity.fitButtons[FitPreset.Contain]!!.performClick()
        val containPixels = captureStagePixels(activity)
        activity.fitButtons[FitPreset.Fill]!!.performClick()
        val fillPixels = captureStagePixels(activity)
        activity.fitButtons[FitPreset.None]!!.performClick()
        val nonePixels = captureStagePixels(activity)

        assertTrue("Cover vs Contain must differ", countDifferingPixels(coverPixels, containPixels) > 2000)
        assertTrue("Cover vs Fill must differ", countDifferingPixels(coverPixels, fillPixels) > 2000)
        assertTrue("Contain vs Fill must differ", countDifferingPixels(containPixels, fillPixels) > 2000)
        assertTrue("Cover vs None must differ", countDifferingPixels(coverPixels, nonePixels) > 1000)
        assertTrue("Contain vs None must differ", countDifferingPixels(containPixels, nonePixels) > 2000)
        assertTrue("Fill vs None must differ", countDifferingPixels(fillPixels, nonePixels) > 1000)

        // Contain leaves letterbox backdrop at top center (110, 8), while Cover fills it with pattern.
        val topCenterIdx = 8 * 220 + 110
        assertTrue(
            "Contain top margin must be stage backdrop",
            containPixels[topCenterIdx] == MediaFitStageView.STAGE_WELL_BG ||
                containPixels[topCenterIdx] == MediaFitStageView.STAGE_CHECKER_ALT,
        )
        assertNotEquals(MediaFitStageView.STAGE_WELL_BG, coverPixels[topCenterIdx])
        assertNotEquals(MediaFitStageView.STAGE_CHECKER_ALT, coverPixels[topCenterIdx])

        // 4. maxEdge = 256 with Portrait 9:16 + Wide + Cover -> 144x256 decoded & deterministic sampling.
        activity.sourceButtons[SourcePreset.Portrait9x16]!!.performClick()
        activity.containerButtons[ContainerPreset.Wide]!!.performClick()
        activity.fitButtons[FitPreset.Cover]!!.performClick()
        activity.maxEdgeButtons[MaxEdgePreset.Cap256]!!.performClick()

        assertEquals(144, activity.evaluation.decodedWidth)
        assertEquals(256, activity.evaluation.decodedHeight)
        val scaledBmp = checkNotNull(activity.stageView.ownedBitmapForTest())
        assertEquals(144, scaledBmp.width)
        assertEquals(256, scaledBmp.height)
        assertTrue("previous 640x360 bitmap must be recycled on resize", initialBmp.isRecycled)

        val scaledPlacement = checkNotNull(activity.evaluation.placement)
        assertEquals(144f, scaledPlacement.srcW, 0.01f)
        assertEquals(340f, scaledPlacement.dstW, 0.01f)
        assertEquals(192f, scaledPlacement.dstH, 0.01f)
        assertTrue(activity.telemetryText.text.toString().contains("Decoded: 144x256"))

        activity.samplingButtons[SamplingPreset.Auto]!!.performClick()
        assertEquals(MediaFitPlacement.ResolvedSampling.LINEAR, activity.evaluation.resolvedSampling)
        assertTrue("Auto magnifying must enable filterBitmap", activity.stageView.isFilterBitmapEnabled)
        assertFalse("LINEAR magnifying must disable mipmaps", scaledBmp.hasMipMap())

        activity.samplingButtons[SamplingPreset.High]!!.performClick()
        assertEquals(MediaFitPlacement.ResolvedSampling.CUBIC, activity.evaluation.resolvedSampling)
        assertTrue("High magnifying must enable filterBitmap", activity.stageView.isFilterBitmapEnabled)
        assertFalse("CUBIC fallback must disable mipmaps", scaledBmp.hasMipMap())
        assertTrue(
            "CUBIC telemetry must document Canvas.drawBitmap bilinear fallback",
            activity.telemetryText.text.toString().contains("bilinear fallback"),
        )

        activity.samplingButtons[SamplingPreset.Nearest]!!.performClick()
        assertEquals(MediaFitPlacement.ResolvedSampling.NEAREST, activity.evaluation.resolvedSampling)
        assertFalse("Nearest must disable filterBitmap", activity.stageView.isFilterBitmapEnabled)
        val magnifiedNearestPixels = captureStagePixels(activity)

        activity.samplingButtons[SamplingPreset.Linear]!!.performClick()
        assertEquals(MediaFitPlacement.ResolvedSampling.LINEAR, activity.evaluation.resolvedSampling)
        assertTrue("Linear must enable filterBitmap", activity.stageView.isFilterBitmapEnabled)
        val magnifiedLinearPixels = captureStagePixels(activity)
        assertTrue(
            "Nearest vs Linear on magnified draw must produce genuinely differing native pixels",
            countDifferingPixels(magnifiedNearestPixels, magnifiedLinearPixels) > 500,
        )

        // Switching to 128px cap downscales further to 72x128 and recycles the 144x256 bitmap.
        activity.maxEdgeButtons[MaxEdgePreset.Cap128]!!.performClick()
        assertEquals(72, activity.evaluation.decodedWidth)
        assertEquals(128, activity.evaluation.decodedHeight)
        assertTrue("144x256 bitmap must be recycled when replaced by 72x128", scaledBmp.isRecycled)

        // 5. ScaleDown on Small 96x96 inside Wide 340x192 -> 96x96 centered at (122, 48), NEAREST.
        activity.maxEdgeButtons[MaxEdgePreset.Full]!!.performClick()
        activity.sourceButtons[SourcePreset.Small96]!!.performClick()
        activity.containerButtons[ContainerPreset.Wide]!!.performClick()
        activity.fitButtons[FitPreset.ScaleDown]!!.performClick()
        activity.samplingButtons[SamplingPreset.Auto]!!.performClick()

        val sdPlacement = checkNotNull(activity.evaluation.placement)
        assertEquals(96f, sdPlacement.dstW, 0.01f)
        assertEquals(96f, sdPlacement.dstH, 0.01f)
        assertEquals(122f, sdPlacement.dstX, 0.01f)
        assertEquals(48f, sdPlacement.dstY, 0.01f)
        assertEquals(96f, sdPlacement.srcW, 0.01f)
        assertEquals(96f, sdPlacement.srcH, 0.01f)

        val sdUnclipped = checkNotNull(activity.evaluation.unclipped)
        assertEquals(122f, sdUnclipped.x, 0.01f)
        assertEquals(48f, sdUnclipped.y, 0.01f)
        assertEquals(96f, sdUnclipped.w, 0.01f)
        assertEquals(96f, sdUnclipped.h, 0.01f)

        assertEquals(MediaFitPlacement.ResolvedSampling.NEAREST, activity.evaluation.resolvedSampling)
        assertFalse("exact 1:1 ScaleDown must disable filterBitmap", activity.stageView.isFilterBitmapEnabled)

        val sdPixels = captureStagePixels(activity)
        val marginPx = sdPixels[8 * 340 + 8]
        val innerPx = sdPixels[96 * 340 + 170]
        assertTrue(
            "ScaleDown outer margin must show stage backdrop",
            marginPx == MediaFitStageView.STAGE_WELL_BG || marginPx == MediaFitStageView.STAGE_CHECKER_ALT,
        )
        assertNotEquals(MediaFitStageView.STAGE_WELL_BG, innerPx)
        assertNotEquals(MediaFitStageView.STAGE_CHECKER_ALT, innerPx)

        // 6. Verify generated constants are bound without duplication and Activity.onDestroy() recycles bitmaps.
        assertEquals(NvMediaFitValues.ImageFit.SCALE_DOWN, activity.state.fit.value)
        assertEquals(NvMediaFitValues.ImageSampling.AUTO, activity.state.sampling.value)

        val liveBitmapBeforeDestroy = checkNotNull(activity.stageView.ownedBitmapForTest())
        assertFalse(liveBitmapBeforeDestroy.isRecycled)

        controller.destroy()
        assertTrue("stageView must be marked disposed on destroy", activity.stageView.isDisposed)
        assertNull("owned bitmap reference must be cleared on destroy", activity.stageView.ownedBitmapForTest())
        assertTrue("owned bitmap must be recycled on destroy", liveBitmapBeforeDestroy.isRecycled)
    }

    @Test
    @GraphicsMode(GraphicsMode.Mode.NATIVE)
    fun magnifiedSmallSourceNearestVsLinearDiffersInNativePixels() {
        val controller = Robolectric.buildActivity(MainActivity::class.java).setup()
        try {
            val activity = controller.get()
            activity.sourceButtons[SourcePreset.Small96]!!.performClick()
            activity.containerButtons[ContainerPreset.Wide]!!.performClick()
            activity.fitButtons[FitPreset.Fill]!!.performClick()
            activity.maxEdgeButtons[MaxEdgePreset.Full]!!.performClick()

            activity.samplingButtons[SamplingPreset.Nearest]!!.performClick()
            val nearestPixels = captureStagePixels(activity)

            activity.samplingButtons[SamplingPreset.Linear]!!.performClick()
            val linearPixels = captureStagePixels(activity)

            val diff = countDifferingPixels(nearestPixels, linearPixels)
            assertTrue(
                "Magnified Small 96x96 -> Wide 340x192 Fill must differ between Nearest and Linear (diff=$diff)",
                diff > 1000,
            )
        } finally {
            controller.destroy()
        }
    }

    @Test
    @GraphicsMode(GraphicsMode.Mode.NATIVE)
    fun zeroByZeroMeasureLayoutAndPostDisposeCallsAreSafe() {
        val controller = Robolectric.buildActivity(MainActivity::class.java).setup()
        val activity = controller.get()
        val stage = activity.stageView

        // 0x0 measure + layout + draw must be a safe no-op.
        stage.measure(
            View.MeasureSpec.makeMeasureSpec(0, View.MeasureSpec.EXACTLY),
            View.MeasureSpec.makeMeasureSpec(0, View.MeasureSpec.EXACTLY),
        )
        assertEquals(0, stage.measuredWidth)
        assertEquals(0, stage.measuredHeight)
        stage.layout(0, 0, 0, 0)

        val scratch = Bitmap.createBitmap(4, 4, Bitmap.Config.ARGB_8888)
        try {
            val canvas = Canvas(scratch)
            stage.draw(canvas)

            // Dispose and verify subsequent draw() and applyEvaluation() do not crash or reallocate.
            val bmpBeforeDispose = checkNotNull(stage.ownedBitmapForTest())
            stage.dispose()
            assertTrue(stage.isDisposed)
            assertTrue(bmpBeforeDispose.isRecycled)
            assertNull(stage.ownedBitmapForTest())

            stage.applyEvaluation(ShowcaseState(fit = FitPreset.Contain, maxEdge = MaxEdgePreset.Cap128).evaluate())
            assertNull("applyEvaluation after dispose must not allocate a bitmap", stage.ownedBitmapForTest())

            stage.measure(
                View.MeasureSpec.makeMeasureSpec(100, View.MeasureSpec.EXACTLY),
                View.MeasureSpec.makeMeasureSpec(100, View.MeasureSpec.EXACTLY),
            )
            stage.layout(0, 0, 100, 100)
            stage.draw(canvas)
            assertNull("draw after dispose must not allocate a bitmap", stage.ownedBitmapForTest())
        } finally {
            scratch.recycle()
            controller.destroy()
        }
    }

    @Test
    fun recreateRestoresAllFivePresets() {
        val controller = Robolectric.buildActivity(MainActivity::class.java).setup()
        try {
            val before = controller.get()
            before.fitButtons[FitPreset.None]!!.performClick()
            before.samplingButtons[SamplingPreset.High]!!.performClick()
            before.sourceButtons[SourcePreset.Portrait9x16]!!.performClick()
            before.containerButtons[ContainerPreset.Tall]!!.performClick()
            before.maxEdgeButtons[MaxEdgePreset.Cap128]!!.performClick()

            val expected = ShowcaseState(
                fit = FitPreset.None,
                sampling = SamplingPreset.High,
                source = SourcePreset.Portrait9x16,
                container = ContainerPreset.Tall,
                maxEdge = MaxEdgePreset.Cap128,
            )
            assertEquals(expected, before.state)

            controller.recreate()
            val after = controller.get()
            assertNotSame(before, after)
            assertEquals(expected, after.state)
            assertEquals(72, after.evaluation.decodedWidth)
            assertEquals(128, after.evaluation.decodedHeight)
            assertTrue(after.summaryText.text.toString().contains("fit=None"))
            assertTrue(after.summaryText.text.toString().contains("sampling=High"))
            assertTrue(after.summaryText.text.toString().contains("cap=128px"))
        } finally {
            controller.destroy()
        }
    }

    @Test
    @GraphicsMode(GraphicsMode.Mode.NATIVE)
    fun detachRecyclesBitmapAndReattachRecreatesItWithoutDisposing() {
        val controller = Robolectric.buildActivity(MainActivity::class.java).setup()
        try {
            val activity = controller.get()
            val stage = activity.stageView
            val parent = stage.parent as ViewGroup
            val originalLp = stage.layoutParams

            assertTrue("stageView should start attached to window", stage.isAttachedToWindow)
            val beforeDetach = checkNotNull(stage.ownedBitmapForTest())
            assertFalse(beforeDetach.isRecycled)

            // Detaching from window recycles and clears the bitmap without marking the view disposed.
            parent.removeView(stage)
            assertFalse("stageView must be detached", stage.isAttachedToWindow)
            assertFalse("detach must not permanently dispose stageView", stage.isDisposed)
            assertNull("detach must clear owned bitmap reference", stage.ownedBitmapForTest())
            assertTrue("detach must recycle owned bitmap", beforeDetach.isRecycled)

            // Re-attaching recreates a live calibration bitmap with the active mipmap flag.
            parent.addView(stage, originalLp)
            assertTrue("stageView must be re-attached", stage.isAttachedToWindow)
            val afterReattach = checkNotNull(stage.ownedBitmapForTest())
            assertNotSame(beforeDetach, afterReattach)
            assertFalse("re-attached bitmap must be live", afterReattach.isRecycled)
            assertEquals(activity.evaluation.decodedWidth, afterReattach.width)
            assertEquals(activity.evaluation.decodedHeight, afterReattach.height)
            assertTrue("re-attached TRILINEAR bitmap must preserve mipmap flag", afterReattach.hasMipMap())

            // Rendering after re-attach paints valid calibration pixels.
            val pixels = captureStagePixels(activity)
            val distinct = HashSet<Int>()
            for (px in pixels) distinct.add(px)
            assertTrue("re-attached render must paint calibration pattern", distinct.size >= 6)
        } finally {
            controller.destroy()
        }
    }

    @Test
    fun unclippedDestRectDiffersFromClippedDstRectInCoverAndOversizedNone() {
        val controller = Robolectric.buildActivity(MainActivity::class.java).setup()
        try {
            val activity = controller.get()

            // Cover: 640x360 inside Square 220x220 -> clipped dst is 220x220, unclipped overflows horizontally.
            activity.sourceButtons[SourcePreset.Landscape16x9]!!.performClick()
            activity.containerButtons[ContainerPreset.Square]!!.performClick()
            activity.fitButtons[FitPreset.Cover]!!.performClick()

            val coverPlacement = checkNotNull(activity.evaluation.placement)
            val coverUnclipped = checkNotNull(activity.evaluation.unclipped)
            assertEquals(0f, coverPlacement.dstX, 0.01f)
            assertEquals(220f, coverPlacement.dstW, 0.01f)
            assertEquals(220f, coverPlacement.dstH, 0.01f)
            assertTrue("Cover unclipped width must exceed clipped dstW", coverUnclipped.w > coverPlacement.dstW + 1f)
            assertTrue("Cover unclipped x must be negative", coverUnclipped.x < 0f)
            assertNotEquals(coverPlacement.dstW, coverUnclipped.w, 0.01f)

            // Oversized None: 640x360 inside Tall 180x260 -> clipped dst is 180x260, unclipped is 640x360 centered.
            activity.containerButtons[ContainerPreset.Tall]!!.performClick()
            activity.fitButtons[FitPreset.None]!!.performClick()

            val nonePlacement = checkNotNull(activity.evaluation.placement)
            val noneUnclipped = checkNotNull(activity.evaluation.unclipped)
            assertEquals(180f, nonePlacement.dstW, 0.01f)
            assertEquals(260f, nonePlacement.dstH, 0.01f)
            assertEquals(640f, noneUnclipped.w, 0.01f)
            assertEquals(360f, noneUnclipped.h, 0.01f)
            assertEquals(-230f, noneUnclipped.x, 0.01f)
            assertEquals(-50f, noneUnclipped.y, 0.01f)
            assertNotEquals(nonePlacement.dstW, noneUnclipped.w, 0.01f)
            assertNotEquals(nonePlacement.dstH, noneUnclipped.h, 0.01f)
        } finally {
            controller.destroy()
        }
    }

    @Test
    fun narrowScreenMeasurePreservesAspectRatioAndChipDrawablesAreReused() {
        val controller = Robolectric.buildActivity(MainActivity::class.java).setup()
        try {
            val activity = controller.get()
            val stage = activity.stageView

            // Measure Wide 340x192 inside a narrow 304px available width (360dp screen minus padding at 1x).
            val narrowWidthPx = 304
            stage.measure(
                View.MeasureSpec.makeMeasureSpec(narrowWidthPx, View.MeasureSpec.AT_MOST),
                View.MeasureSpec.makeMeasureSpec(0, View.MeasureSpec.UNSPECIFIED),
            )
            assertEquals(narrowWidthPx, stage.measuredWidth)
            val expectedAspect = 340f / 192f
            val actualAspect = stage.measuredWidth.toFloat() / stage.measuredHeight.toFloat()
            assertEquals(
                "narrow width measure must preserve Wide 340x192 aspect ratio",
                expectedAspect,
                actualAspect,
                0.02f,
            )

            // Chip buttons must reuse their GradientDrawable instance across state clicks.
            val coverBg = activity.fitButtons[FitPreset.Cover]!!.background
            val containBg = activity.fitButtons[FitPreset.Contain]!!.background
            assertNotNull(coverBg)
            assertNotNull(containBg)

            // Lay out once so isLayoutRequested starts false, then click a non-container preset.
            stage.layout(0, 0, stage.measuredWidth, stage.measuredHeight)
            assertFalse(stage.isLayoutRequested)

            activity.fitButtons[FitPreset.Contain]!!.performClick()
            assertSame("Cover chip must reuse its GradientDrawable", coverBg, activity.fitButtons[FitPreset.Cover]!!.background)
            assertSame("Contain chip must reuse its GradientDrawable", containBg, activity.fitButtons[FitPreset.Contain]!!.background)
            assertFalse("changing Fit without changing Box must not trigger requestLayout()", stage.isLayoutRequested)

            // Changing Box preset must trigger requestLayout().
            activity.containerButtons[ContainerPreset.Tall]!!.performClick()
            assertTrue("changing Box preset must trigger requestLayout()", stage.isLayoutRequested)
        } finally {
            controller.destroy()
        }
    }

    @Test
    @Config(qualifiers = "w360dp-h640dp-xhdpi")
    fun xhdpiNarrowPhoneScalesByDensityAndClampsWideStageProportionally() {
        val controller = Robolectric.buildActivity(MainActivity::class.java).setup()
        try {
            val activity = controller.get()
            val stage = activity.stageView

            // Unconstrained Wide 340x192 at xhdpi (2.0x) measures to 680x384 px.
            stage.measure(
                View.MeasureSpec.makeMeasureSpec(0, View.MeasureSpec.UNSPECIFIED),
                View.MeasureSpec.makeMeasureSpec(0, View.MeasureSpec.UNSPECIFIED),
            )
            assertEquals(680, stage.measuredWidth)
            assertEquals(384, stage.measuredHeight)

            // Constrained to 304dp (608px at 2x) inside a 360dp narrow phone, Wide scales uniformly.
            stage.measure(
                View.MeasureSpec.makeMeasureSpec(608, View.MeasureSpec.AT_MOST),
                View.MeasureSpec.makeMeasureSpec(0, View.MeasureSpec.UNSPECIFIED),
            )
            assertEquals(608, stage.measuredWidth)
            assertEquals(343, stage.measuredHeight)
            assertEquals(340f / 192f, stage.measuredWidth.toFloat() / stage.measuredHeight.toFloat(), 0.01f)
        } finally {
            controller.destroy()
        }
    }
}
