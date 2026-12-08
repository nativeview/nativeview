package io.github.nativeview.svg.example

import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.view.View
import android.widget.Button
import android.widget.TextView
import io.github.nativeview.android.NvAndroidPaintView
import io.github.nativeview.host.Xxh64
import io.github.nativeview.modules.svg.SvgModel
import io.github.nativeview.modules.svg.generated.NvSvgPicture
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

    private fun pixelHash(bitmap: Bitmap): Long {
        val pixels = IntArray(bitmap.width * bitmap.height)
        bitmap.getPixels(pixels, 0, bitmap.width, 0, 0, bitmap.width, bitmap.height)
        val buf = ByteBuffer.allocate(pixels.size * 4).order(ByteOrder.LITTLE_ENDIAN)
        for (px in pixels) buf.putInt(px)
        return Xxh64.hash(buf.array(), 0, buf.capacity(), 0L)
    }

    private fun countNonTransparent(bitmap: Bitmap, xStart: Int = 0, xEnd: Int = bitmap.width): Int {
        var count = 0
        for (y in 0 until bitmap.height) {
            for (x in xStart until xEnd) {
                if (Color.alpha(bitmap.getPixel(x, y)) > 16) count++
            }
        }
        return count
    }

    @Test
    fun launchesAndRendersRealSvgPaintViewWithCanonicalPicture() {
        val controller = Robolectric.buildActivity(MainActivity::class.java).setup()
        val activity = controller.get()
        try {
            val view = activity.stageHost.svgView()
            assertTrue("nv.svg must realize NvAndroidPaintView", view is NvAndroidPaintView)
            assertNull("picture must pass NvSvgPicture.validate", NvSvgPicture.validate(activity.stageHost.lastPictureBytes))
            val decoded = SvgModel.decode(activity.stageHost.lastPictureBytes, false, 0, false, 65536)
            assertNotNull("picture must pass SvgModel.decode with valid XXH64 content hash", decoded)
            assertTrue("picture must contain currentColor paints", decoded!!.hasCurrentColor())

            val bmp = activity.stageHost.renderSnapshot(320, 140)
            assertTrue("rendered SVG must have substantial non-transparent coverage", countNonTransparent(bmp) > 4000)
        } finally {
            controller.destroy()
        }
    }

    @Test
    fun switchesAllFourScenesAndProducesDistinctNonEmptyPixels() {
        val controller = Robolectric.buildActivity(MainActivity::class.java).setup()
        val activity = controller.get()
        try {
            val hashes = LinkedHashMap<ShowcaseScene, Long>()
            for (scene in ShowcaseScene.entries) {
                activity.requireByTag<Button>(scene.tag).performClick()
                assertEquals(scene, activity.config.scene)
                assertNull(NvSvgPicture.validate(activity.stageHost.lastPictureBytes))
                val status = activity.requireByTag<TextView>(MainActivity.TAG_STATUS).text.toString()
                assertTrue("status mentions ${scene.label}: $status", status.contains(scene.label))

                val bmp = activity.stageHost.renderSnapshot(320, 140)
                assertTrue("scene ${scene.name} must paint visible pixels", countNonTransparent(bmp) > 2500)
                hashes[scene] = pixelHash(bmp)
            }
            assertEquals("all 4 SVG scenes must render distinct pixel outputs", 4, hashes.values.toSet().size)
        } finally {
            controller.destroy()
        }
    }

    @Test
    fun switchesAllFourTintModesIncludingInheritedTypographyColor() {
        val controller = Robolectric.buildActivity(MainActivity::class.java).setup()
        val activity = controller.get()
        try {
            val hashes = LinkedHashMap<ShowcaseTint, Long>()
            for (tint in ShowcaseTint.entries) {
                activity.requireByTag<Button>(tint.tag).performClick()
                assertEquals(tint, activity.config.tint)
                val bmp = activity.stageHost.renderSnapshot(320, 140)
                hashes[tint] = pixelHash(bmp)

                // Bell body interior at viewBox (160, 64) uses solid currentColor fill.
                val bellPx = bmp.getPixel(160, 64)
                val expectedRgba = tint.packedRgba ?: INHERITED_TEXT_COLOR_RGBA
                val er = expectedRgba and 0xFF
                val eg = (expectedRgba ushr 8) and 0xFF
                val eb = (expectedRgba ushr 16) and 0xFF
                assertTrue(
                    "tint ${tint.name}: bell pixel expected ($er,$eg,$eb,255), got " +
                        "(${Color.red(bellPx)},${Color.green(bellPx)},${Color.blue(bellPx)},${Color.alpha(bellPx)})",
                    Color.alpha(bellPx) == 255 &&
                        abs(Color.red(bellPx) - er) <= 3 &&
                        abs(Color.green(bellPx) - eg) <= 3 &&
                        abs(Color.blue(bellPx) - eb) <= 3,
                )

                // Fixed coral notification dot at (186, 34) must stay untinted coral (244, 63, 94).
                val dotPx = bmp.getPixel(186, 34)
                assertTrue(
                    "fixed coral dot must stay untinted under ${tint.name}",
                    Color.alpha(dotPx) == 255 &&
                        abs(Color.red(dotPx) - 244) <= 3 &&
                        abs(Color.green(dotPx) - 63) <= 3 &&
                        abs(Color.blue(dotPx) - 94) <= 3,
                )
            }
            assertEquals("all 4 tint modes must render distinct bitmaps", 4, hashes.values.toSet().size)
        } finally {
            controller.destroy()
        }
    }

    @Test
    fun rtlAndMirrorDirectionalHorizontallyMirrorsRenderedPixels() {
        val controller = Robolectric.buildActivity(MainActivity::class.java).setup()
        val activity = controller.get()
        try {
            activity.requireByTag<Button>(ShowcaseScene.RtlMirroring.tag).performClick()
            assertFalse(activity.config.isRtl)
            assertTrue("RTL scene enables mirror_directional by default", activity.config.mirrorDirectional)

            val ltrBmp = activity.stageHost.renderSnapshot(320, 140)
            val ltrLeft = countNonTransparent(ltrBmp, 0, 160)
            val ltrRight = countNonTransparent(ltrBmp, 160, 320)
            assertTrue("LTR directional chevron must be heavily left-weighted ($ltrLeft vs $ltrRight)", ltrLeft > ltrRight * 5)

            // Toggle RTL -> horizontal mirroring shifts mass cleanly to the right half!
            activity.requireByTag<Button>(MainActivity.TAG_BTN_RTL).performClick()
            assertTrue(activity.config.isRtl)
            val rtlBmp = activity.stageHost.renderSnapshot(320, 140)
            val rtlLeft = countNonTransparent(rtlBmp, 0, 160)
            val rtlRight = countNonTransparent(rtlBmp, 160, 320)
            assertTrue("RTL mirrored chevron must be heavily right-weighted ($rtlRight vs $rtlLeft)", rtlRight > rtlLeft * 5)
            assertNotEquals("RTL mirrored bitmap must differ from LTR", pixelHash(ltrBmp), pixelHash(rtlBmp))

            // Verify pixel symmetry: sampled center of chevron body (60, 70) in LTR mirrors to (259, 70) in RTL.
            assertEquals(ltrBmp.getPixel(60, 70), rtlBmp.getPixel(319 - 60, 70))

            // Disabling mirror_directional while RTL stays ON reverts to unmirrored LTR output.
            activity.requireByTag<Button>(MainActivity.TAG_BTN_MIRROR).performClick()
            assertFalse(activity.config.mirrorDirectional)
            val unmirroredRtlBmp = activity.stageHost.renderSnapshot(320, 140)
            assertEquals("disabling mirror_directional under RTL restores LTR pixels", pixelHash(ltrBmp), pixelHash(unmirroredRtlBmp))
        } finally {
            controller.destroy()
        }
    }

    @Test
    fun switchesFitModesAndZoomLevelsUpdatingRectsAndRenderedPixels() {
        val controller = Robolectric.buildActivity(MainActivity::class.java).setup()
        val activity = controller.get()
        try {
            val fitRects = HashSet<StageRect>()
            val fitHashes = HashSet<Long>()
            for (fit in ShowcaseFitMode.entries) {
                activity.requireByTag<Button>(fit.tag).performClick()
                assertEquals(fit, activity.config.fitMode)
                fitRects.add(activity.stageHost.lastSvgRect)
                val bmp = activity.stageHost.renderSnapshot()
                assertTrue("fit ${fit.name} must render visible pixels", countNonTransparent(bmp) > 500)
                fitHashes.add(pixelHash(bmp))
            }
            assertEquals("all 3 container fit modes must yield distinct layout rects", 3, fitRects.size)
            assertEquals("all 3 container fit modes must produce distinct snapshots", 3, fitHashes.size)

            activity.requireByTag<Button>(ShowcaseFitMode.Wide.tag).performClick()
            val zoomHashes = HashSet<Long>()
            for (zoom in ShowcaseZoom.entries) {
                activity.requireByTag<Button>(zoom.tag).performClick()
                assertEquals(zoom, activity.config.zoom)
                zoomHashes.add(pixelHash(activity.stageHost.renderSnapshot(320, 140)))
            }
            assertEquals("all 3 zoom presets must render distinct pixels", 3, zoomHashes.size)
        } finally {
            controller.destroy()
        }
    }

    @Test
    fun recreatePreservesStateAndDestroyCleansUp() {
        val controller = Robolectric.buildActivity(MainActivity::class.java).setup()
        val first = controller.get()
        first.requireByTag<Button>(ShowcaseScene.TransformsClip.tag).performClick()
        first.requireByTag<Button>(ShowcaseTint.Forest.tag).performClick()
        first.requireByTag<Button>(MainActivity.TAG_BTN_RTL).performClick()
        first.requireByTag<Button>(MainActivity.TAG_BTN_MIRROR).performClick()
        first.requireByTag<Button>(ShowcaseFitMode.Square.tag).performClick()
        first.requireByTag<Button>(ShowcaseZoom.Compact.tag).performClick()

        val recreated = controller.recreate()
        val second = recreated.get()
        assertEquals(ShowcaseScene.TransformsClip, second.config.scene)
        assertEquals(ShowcaseTint.Forest, second.config.tint)
        assertTrue(second.config.isRtl)
        assertTrue(second.config.mirrorDirectional)
        assertEquals(ShowcaseFitMode.Square, second.config.fitMode)
        assertEquals(ShowcaseZoom.Compact, second.config.zoom)
        assertTrue(countNonTransparent(second.stageHost.renderSnapshot()) > 500)

        recreated.destroy()
        assertTrue(second.stageHost.isDisposed)
        assertNull(second.stageHost.svgView())
    }

    @Test
    fun containerNodeResizesOnSubsequentFramesAndSmallViewportStaysBounded() {
        val controller = Robolectric.buildActivity(MainActivity::class.java).setup()
        val activity = controller.get()
        try {
            val container = checkNotNull(activity.stageHost.containerView()) { "node 2 container must be realized" }
            val initialWidth = container.layoutParams.width
            activity.stageHost.apply(activity.config, 600f, 180f)
            val expandedWidth = container.layoutParams.width
            assertTrue(
                "node 2 container LayoutParams.width must grow on frame 2+ resize ($initialWidth -> $expandedWidth)",
                expandedWidth > initialWidth,
            )
            assertTrue(
                "node 2 container LayoutParams.width should match 600dp ($expandedWidth)",
                expandedWidth >= (599f * activity.stageHost.density).toInt(),
            )

            // Small viewport must not clamp up to 96dp / 64dp floors.
            activity.stageHost.apply(activity.config, 48f, 32f)
            assertEquals(48f, activity.stageHost.lastWidthDp, 1e-4f)
            assertEquals(32f, activity.stageHost.lastHeightDp, 1e-4f)
            for (fit in ShowcaseFitMode.entries) {
                val rect = fit.svgRect(48f, 32f)
                assertTrue("fit ${fit.name} width must fit within 48dp: $rect", rect.width in 1f..48f)
                assertTrue("fit ${fit.name} height must fit within 32dp: $rect", rect.height in 1f..32f)
            }
        } finally {
            controller.destroy()
        }
    }

    @Test
    fun stageRootHierarchyRendersAndSnapshotRestoresViewBounds() {
        val controller = Robolectric.buildActivity(MainActivity::class.java).setup()
        val activity = controller.get()
        try {
            val stageRoot = activity.stageHost.stageRoot
            val w = 340
            val h = 180
            stageRoot.measure(
                View.MeasureSpec.makeMeasureSpec(w, View.MeasureSpec.EXACTLY),
                View.MeasureSpec.makeMeasureSpec(h, View.MeasureSpec.EXACTLY),
            )
            stageRoot.layout(0, 0, w, h)
            val stageBmp = Bitmap.createBitmap(w, h, Bitmap.Config.ARGB_8888)
            stageRoot.draw(Canvas(stageBmp))
            val stageBg = Color.parseColor("#0B1120")
            var paintedPixels = 0
            for (y in 0 until h step 2) {
                for (x in 0 until w step 2) {
                    if (stageBmp.getPixel(x, y) != stageBg) paintedPixels++
                }
            }
            assertTrue("stageRoot hierarchy draw must paint SVG pixels beyond background ($paintedPixels)", paintedPixels > 500)

            val svgView = checkNotNull(activity.stageHost.svgView())
            val beforeBounds = listOf(svgView.left, svgView.top, svgView.right, svgView.bottom)
            activity.stageHost.renderSnapshot(96, 48)
            val afterBounds = listOf(svgView.left, svgView.top, svgView.right, svgView.bottom)
            assertEquals("renderSnapshot must restore prior view layout bounds", beforeBounds, afterBounds)
        } finally {
            controller.destroy()
        }
    }
}
