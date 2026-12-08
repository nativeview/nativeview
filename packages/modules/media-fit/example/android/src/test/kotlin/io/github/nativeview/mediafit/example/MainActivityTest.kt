package io.github.nativeview.mediafit.example

import android.graphics.Bitmap
import android.graphics.Canvas
import android.view.View
import io.github.nativeview.mediafit.MediaFitPlacement
import io.github.nativeview.mediafit.generated.NvMediaFitValues
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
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

        // 1. Initial launch draws non-uniform quadrant calibration pixels onto the stage.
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

        activity.samplingButtons[SamplingPreset.High]!!.performClick()
        assertEquals(MediaFitPlacement.ResolvedSampling.CUBIC, activity.evaluation.resolvedSampling)
        assertTrue("High magnifying must enable filterBitmap", activity.stageView.isFilterBitmapEnabled)

        activity.samplingButtons[SamplingPreset.Nearest]!!.performClick()
        assertEquals(MediaFitPlacement.ResolvedSampling.NEAREST, activity.evaluation.resolvedSampling)
        assertFalse("Nearest must disable filterBitmap", activity.stageView.isFilterBitmapEnabled)

        activity.samplingButtons[SamplingPreset.Linear]!!.performClick()
        assertEquals(MediaFitPlacement.ResolvedSampling.LINEAR, activity.evaluation.resolvedSampling)
        assertTrue("Linear must enable filterBitmap", activity.stageView.isFilterBitmapEnabled)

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
}
