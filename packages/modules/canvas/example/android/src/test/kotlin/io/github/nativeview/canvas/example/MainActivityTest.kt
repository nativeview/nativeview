package io.github.nativeview.canvas.example

import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.view.View
import android.widget.Button
import android.widget.TextView
import io.github.nativeview.android.NvAndroidPaintView
import io.github.nativeview.host.Xxh64
import io.github.nativeview.modules.canvas.DrawList
import java.nio.ByteBuffer
import java.nio.ByteOrder
import kotlin.math.abs
import org.junit.Assert.assertEquals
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

    private fun distinctColorCount(bitmap: Bitmap): Int {
        val colors = HashSet<Int>()
        for (y in 0 until bitmap.height step 2) {
            for (x in 0 until bitmap.width step 2) {
                colors.add(bitmap.getPixel(x, y))
            }
        }
        return colors.size
    }

    private fun assertRgbNear(bitmap: Bitmap, label: String, x: Int, y: Int, r: Int, g: Int, b: Int, tol: Int = 3) {
        val argb = bitmap.getPixel(x, y)
        val ga = Color.alpha(argb)
        val gr = Color.red(argb)
        val gg = Color.green(argb)
        val gb = Color.blue(argb)
        assertTrue(
            "probe '$label' at ($x,$y): expected ($r,$g,$b,255) +/-$tol, got ($gr,$gg,$gb,$ga)",
            ga == 255 && abs(gr - r) <= tol && abs(gg - g) <= tol && abs(gb - b) <= tol,
        )
    }

    @Test
    fun launchesAndRendersRealCanvasPaintViewWithValidDrawList() {
        val controller = Robolectric.buildActivity(MainActivity::class.java).setup()
        val activity = controller.get()
        try {
            val view = activity.stageHost.canvasView()
            assertTrue("nv.canvas must realize NvAndroidPaintView", view is NvAndroidPaintView)
            assertNull("draw list must validate cleanly", DrawList.validate(activity.stageHost.lastDrawListBytes))
            assertTrue("draw list must contain ops", activity.stageHost.lastMetrics.opCount > 10)

            val bmp = activity.stageHost.renderSnapshot(320, 200)
            assertTrue("rendered primitives scene must contain many distinct colors", distinctColorCount(bmp) >= 8)
            assertEquals(255, Color.alpha(bmp.getPixel(160, 100)))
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
                assertNull(DrawList.validate(activity.stageHost.lastDrawListBytes))
                val status = activity.requireByTag<TextView>(MainActivity.TAG_STATUS).text.toString()
                assertTrue("status mentions ${scene.label}: $status", status.contains(scene.label))

                val bmp = activity.stageHost.renderSnapshot(320, 200)
                assertTrue("scene ${scene.name} must render multiple colors", distinctColorCount(bmp) >= 5)
                hashes[scene] = pixelHash(bmp)
            }
            assertEquals("all 4 scenes must render distinct pixel outputs", 4, hashes.values.toSet().size)
        } finally {
            controller.destroy()
        }
    }

    @Test
    fun switchesPalettesZoomClipAndStepFrameUpdatingRenderedPixels() {
        val controller = Robolectric.buildActivity(MainActivity::class.java).setup()
        val activity = controller.get()
        try {
            val paletteHashes = HashSet<Long>()
            for (palette in ShowcasePalette.entries) {
                activity.requireByTag<Button>(palette.tag).performClick()
                assertEquals(palette, activity.config.palette)
                paletteHashes.add(pixelHash(activity.stageHost.renderSnapshot(320, 200)))
            }
            assertEquals("all 3 palettes must produce distinct renders", 3, paletteHashes.size)

            val zoomHashes = HashSet<Long>()
            for (zoom in ShowcaseZoom.entries) {
                activity.requireByTag<Button>(zoom.tag).performClick()
                assertEquals(zoom, activity.config.zoom)
                zoomHashes.add(pixelHash(activity.stageHost.renderSnapshot(320, 200)))
            }
            assertEquals("all 3 zoom levels must produce distinct renders", 3, zoomHashes.size)

            val beforeClipHash = pixelHash(activity.stageHost.renderSnapshot(320, 200))
            activity.requireByTag<Button>(MainActivity.TAG_BTN_CLIP).performClick()
            assertTrue(activity.config.clipEnabled)
            val afterClipHash = pixelHash(activity.stageHost.renderSnapshot(320, 200))
            assertNotEquals("toggling clip mask must change rendered pixels", beforeClipHash, afterClipHash)

            val genBefore = activity.stageHost.generation
            activity.requireByTag<Button>(MainActivity.TAG_BTN_STEP_FRAME).performClick()
            assertEquals(1, activity.config.phaseStep)
            assertEquals(genBefore + 1, activity.stageHost.generation)
            val afterStepHash = pixelHash(activity.stageHost.renderSnapshot(320, 200))
            assertNotEquals("stepping frame must change rendered pixels", afterClipHash, afterStepHash)

            activity.requireByTag<Button>(MainActivity.TAG_BTN_RESET).performClick()
            assertEquals(0, activity.config.phaseStep)
        } finally {
            controller.destroy()
        }
    }

    @Test
    fun parity96x96SceneMatchesAllTwelveCanonicalColorProbes() {
        val controller = Robolectric.buildActivity(MainActivity::class.java).setup()
        val activity = controller.get()
        try {
            activity.requireByTag<Button>(ShowcaseScene.Parity96.tag).performClick()
            val bmp = activity.stageHost.renderSnapshot(320, 200)

            assertRgbNear(bmp, "clear", 2, 2, 10, 20, 30)
            assertRgbNear(bmp, "fill_rect", 16, 16, 220, 38, 38)
            assertRgbNear(bmp, "rounded_rect_center", 46, 16, 16, 185, 129)
            assertRgbNear(bmp, "rounded_rect_corner_bg", 34, 4, 10, 20, 30)
            assertRgbNear(bmp, "fill_circle", 76, 16, 37, 99, 235)
            assertRgbNear(bmp, "translucent_blend", 16, 34, 133, 138, 143)
            assertRgbNear(bmp, "stroke_line", 48, 42, 245, 158, 11)
            val apex = bmp.getPixel(48, 52)
            assertTrue("polyline apex bright pink", Color.alpha(apex) == 255 && Color.red(apex) > 200 && Color.blue(apex) > 120)
            assertRgbNear(bmp, "single_point_polyline_dot", 84, 80, 251, 146, 60)
            assertRgbNear(bmp, "clipped_rect_inside", 25, 80, 255, 255, 255)
            assertRgbNear(bmp, "clipped_rect_outside", 50, 80, 10, 20, 30)
            assertRgbNear(bmp, "post_restore_clip_rect", 60, 80, 56, 189, 248)
        } finally {
            controller.destroy()
        }
    }

    @Test
    fun recreatePreservesStateAndDestroyCleansUp() {
        val controller = Robolectric.buildActivity(MainActivity::class.java).setup()
        val first = controller.get()
        first.requireByTag<Button>(ShowcaseScene.ClipStack.tag).performClick()
        first.requireByTag<Button>(ShowcasePalette.Sunset.tag).performClick()
        first.requireByTag<Button>(ShowcaseZoom.Enlarged.tag).performClick()
        first.requireByTag<Button>(MainActivity.TAG_BTN_CLIP).performClick()
        first.requireByTag<Button>(MainActivity.TAG_BTN_STEP_FRAME).performClick()

        val recreated = controller.recreate()
        val second = recreated.get()
        assertEquals(ShowcaseScene.ClipStack, second.config.scene)
        assertEquals(ShowcasePalette.Sunset, second.config.palette)
        assertEquals(ShowcaseZoom.Enlarged, second.config.zoom)
        assertTrue(second.config.clipEnabled)
        assertEquals(1, second.config.phaseStep)
        assertTrue(distinctColorCount(second.stageHost.renderSnapshot(320, 200)) >= 5)

        recreated.destroy()
        assertTrue(second.stageHost.isDisposed)
        assertNull(second.stageHost.canvasView())
    }

    @Test
    fun smallViewportEncodesValidDrawListsAcrossAllScenesWithoutFloorClamp() {
        val controller = Robolectric.buildActivity(MainActivity::class.java).setup()
        val activity = controller.get()
        try {
            for (scene in ShowcaseScene.entries) {
                val cfg = ShowcaseConfig(scene = scene, clipEnabled = true, zoom = ShowcaseZoom.Compact)
                activity.stageHost.apply(cfg, 64f, 48f)
                assertEquals(64f, activity.stageHost.lastWidthDp, 1e-4f)
                assertEquals(48f, activity.stageHost.lastHeightDp, 1e-4f)
                assertNull("64x48 draw list must validate for ${scene.name}", DrawList.validate(activity.stageHost.lastDrawListBytes))
                val bmp = activity.stageHost.renderSnapshot(64, 48)
                assertEquals(255, Color.alpha(bmp.getPixel(32, 24)))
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
            val w = 320
            val h = 200
            stageRoot.measure(
                View.MeasureSpec.makeMeasureSpec(w, View.MeasureSpec.EXACTLY),
                View.MeasureSpec.makeMeasureSpec(h, View.MeasureSpec.EXACTLY),
            )
            stageRoot.layout(0, 0, w, h)
            val stageBmp = Bitmap.createBitmap(w, h, Bitmap.Config.ARGB_8888)
            stageRoot.draw(Canvas(stageBmp))
            assertTrue("stageRoot hierarchy draw must contain multiple colors", distinctColorCount(stageBmp) >= 8)

            val canvasView = checkNotNull(activity.stageHost.canvasView())
            val beforeBounds = listOf(canvasView.left, canvasView.top, canvasView.right, canvasView.bottom)
            activity.stageHost.renderSnapshot(96, 64)
            val afterBounds = listOf(canvasView.left, canvasView.top, canvasView.right, canvasView.bottom)
            assertEquals("renderSnapshot must restore prior view layout bounds", beforeBounds, afterBounds)
        } finally {
            controller.destroy()
        }
    }
}
