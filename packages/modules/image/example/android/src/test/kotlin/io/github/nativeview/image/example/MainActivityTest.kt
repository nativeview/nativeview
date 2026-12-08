package io.github.nativeview.image.example

import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.drawable.BitmapDrawable
import android.graphics.drawable.GradientDrawable
import android.view.View
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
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
class MainActivityTest {
    private fun renderPrimary(activity: MainActivity): Bitmap {
        val iv = checkNotNull(activity.stageHost.primaryImageView())
        val w = iv.layoutParams?.width?.takeIf { it > 0 } ?: 180
        val h = iv.layoutParams?.height?.takeIf { it > 0 } ?: 180
        iv.measure(
            View.MeasureSpec.makeMeasureSpec(w, View.MeasureSpec.EXACTLY),
            View.MeasureSpec.makeMeasureSpec(h, View.MeasureSpec.EXACTLY),
        )
        iv.layout(0, 0, w, h)
        val bmp = Bitmap.createBitmap(w, h, Bitmap.Config.ARGB_8888)
        val canvas = Canvas(bmp)
        canvas.drawColor(STAGE_BACKDROP_ARGB)
        iv.draw(canvas)
        return bmp
    }

    private fun diffPixels(a: Bitmap, b: Bitmap): Int {
        assertEquals(a.width, b.width)
        assertEquals(a.height, b.height)
        var diff = 0
        for (y in 0 until a.height) {
            for (x in 0 until a.width) {
                val pa = a.getPixel(x, y)
                val pb = b.getPixel(x, y)
                if (kotlin.math.abs(Color.red(pa) - Color.red(pb)) > 3 ||
                    kotlin.math.abs(Color.green(pa) - Color.green(pb)) > 3 ||
                    kotlin.math.abs(Color.blue(pa) - Color.blue(pb)) > 3
                ) {
                    diff++
                }
            }
        }
        return diff
    }

    @Test
    @GraphicsMode(GraphicsMode.Mode.NATIVE)
    fun activityMountsImageViewsAndRendersPresetsFitsTintsAndDataUris() {
        val controller = Robolectric.buildActivity(MainActivity::class.java).setup()
        val activity = controller.get()

        // 1. Primary + all 5 comparison ImageViews mount with non-null drawables and alt contentDescription.
        val primary = activity.stageHost.primaryImageView()
        assertNotNull(primary)
        assertNotNull(primary?.drawable)
        assertTrue(primary?.contentDescription?.toString()?.contains("Landscape 2:1") == true)
        for (fit in ShowcaseFit.entries) {
            assertNotNull("compare ImageView for $fit", activity.stageHost.compareImageView(fit))
        }

        // 2. All 4 presets render pairwise-distinct bitmaps; data URI matches inline bytes identically.
        val presetBitmaps = ShowcasePreset.entries.map { p ->
            activity.presetButtons[p]!!.performClick()
            renderPrimary(activity)
        }
        for (i in presetBitmaps.indices) {
            for (j in i + 1 until presetBitmaps.size) {
                assertTrue(
                    "preset $i vs $j must differ",
                    diffPixels(presetBitmaps[i], presetBitmaps[j]) > 64,
                )
            }
        }
        activity.updateConfig(ShowcaseConfig(preset = ShowcasePreset.LandscapeBands), useDataUri = true)
        val uriBmp = renderPrimary(activity)
        assertEquals(0, diffPixels(presetBitmaps[0], uriBmp))

        // 3. Cover vs Contain vs Fill vs None diverge on 180x180; None vs ScaleDown diverge on 48x48.
        activity.updateConfig(ShowcaseConfig(fit = ShowcaseFit.Cover, stage = ShowcaseStage.Square))
        val coverBmp = renderPrimary(activity)
        activity.updateConfig(ShowcaseConfig(fit = ShowcaseFit.Contain, stage = ShowcaseStage.Square))
        val containBmp = renderPrimary(activity)
        activity.updateConfig(ShowcaseConfig(fit = ShowcaseFit.Fill, stage = ShowcaseStage.Square))
        val fillBmp = renderPrimary(activity)
        activity.updateConfig(ShowcaseConfig(fit = ShowcaseFit.None, stage = ShowcaseStage.Square))
        val noneBmp = renderPrimary(activity)
        assertTrue(diffPixels(coverBmp, containBmp) > 500)
        assertTrue(diffPixels(containBmp, fillBmp) > 500)
        assertTrue(diffPixels(coverBmp, fillBmp) > 500)
        assertTrue(diffPixels(containBmp, noneBmp) > 500)
        assertEquals(STAGE_BACKDROP_ARGB, containBmp.getPixel(90, 6))
        assertTrue(coverBmp.getPixel(90, 6) != STAGE_BACKDROP_ARGB)

        activity.updateConfig(ShowcaseConfig(fit = ShowcaseFit.None, stage = ShowcaseStage.Compact))
        val compactNone = renderPrimary(activity)
        activity.updateConfig(ShowcaseConfig(fit = ShowcaseFit.ScaleDown, stage = ShowcaseStage.Compact))
        val compactSd = renderPrimary(activity)
        assertTrue(diffPixels(compactNone, compactSd) > 64)

        // 4. AlphaBadge keeps transparent corners while Cyan and Rose tint only the opaque center.
        activity.updateConfig(
            ShowcaseConfig(
                preset = ShowcasePreset.AlphaBadge,
                fit = ShowcaseFit.Contain,
                tint = ShowcaseTint.Cyan,
            ),
        )
        val cyanBmp = renderPrimary(activity)
        assertNotNull(activity.stageHost.primaryImageView()?.colorFilter)
        activity.updateConfig(
            ShowcaseConfig(
                preset = ShowcasePreset.AlphaBadge,
                fit = ShowcaseFit.Contain,
                tint = ShowcaseTint.Rose,
            ),
        )
        val roseBmp = renderPrimary(activity)
        assertTrue(diffPixels(cyanBmp, roseBmp) > 200)
        assertEquals(STAGE_BACKDROP_ARGB, cyanBmp.getPixel(4, 4))
        val cCenter = cyanBmp.getPixel(90, 90)
        val rCenter = roseBmp.getPixel(90, 90)
        assertTrue(Color.blue(cCenter) > Color.red(cCenter))
        assertTrue(Color.red(rCenter) > Color.blue(rCenter))

        // Clearing tint removes colorFilter.
        activity.tintButtons[ShowcaseTint.Original]!!.performClick()
        assertNull(activity.stageHost.primaryImageView()?.colorFilter)

        // 5. Rounded 18px toggles clipToOutline and outline radius on the primary ImageView.
        val ivBeforeRound = checkNotNull(activity.stageHost.primaryImageView())
        assertFalse("unrounded image does not clipToOutline", ivBeforeRound.clipToOutline)
        activity.roundedButton.performClick()
        assertTrue(activity.config.rounded)
        assertEquals("Rounded: On", activity.roundedButton.text.toString())
        val ivRounded = checkNotNull(activity.stageHost.primaryImageView())
        assertTrue("rounded image enables clipToOutline", ivRounded.clipToOutline)
        val roundedBg = ivRounded.background as? GradientDrawable
        assertNotNull("rounded image installs GradientDrawable outline", roundedBg)
        assertEquals(18f * activity.stageHost.density, roundedBg!!.cornerRadius, 0.01f)
        activity.roundedButton.performClick()
        assertFalse(activity.config.rounded)
        assertFalse("clearing rounded disables clipToOutline", ivRounded.clipToOutline)
        assertEquals(0f, (ivRounded.background as GradientDrawable).cornerRadius, 0.01f)

        // 6. Sampling Nearest vs Linear on upscaled 8x8 PixelSprite toggles BitmapDrawable filter flag and rendered pixels.
        activity.updateConfig(
            ShowcaseConfig(
                preset = ShowcasePreset.PixelSprite,
                fit = ShowcaseFit.Contain,
                sampling = ShowcaseSampling.Nearest,
                stage = ShowcaseStage.Square,
            ),
        )
        val nearestDrawable = checkNotNull(activity.stageHost.primaryImageView()?.drawable as? BitmapDrawable)
        assertFalse("Nearest sampling disables filterBitmap", nearestDrawable.paint.isFilterBitmap)
        val nearestBmp = renderPrimary(activity)

        activity.samplingButtons[ShowcaseSampling.Linear]!!.performClick()
        val linearDrawable = checkNotNull(activity.stageHost.primaryImageView()?.drawable as? BitmapDrawable)
        assertTrue("Linear sampling enables filterBitmap", linearDrawable.paint.isFilterBitmap)
        val linearBmp = renderPrimary(activity)
        assertTrue(
            "Nearest vs Linear upscaling of 8x8 PixelSprite must diverge visually",
            diffPixels(nearestBmp, linearBmp) > 64,
        )

        // 7. Teardown disposes renderer and closes the owned bitmap cache cleanly.
        controller.destroy()
        assertTrue(activity.stageHost.isDisposed)
    }
}
