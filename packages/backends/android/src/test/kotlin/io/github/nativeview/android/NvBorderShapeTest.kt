package io.github.nativeview.android

import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Outline
import android.view.MotionEvent
import io.github.nativeview.android.internal.NvBoxDrawable
import io.github.nativeview.android.internal.NvBoxOutline
import io.github.nativeview.android.internal.NvBoxPainter
import io.github.nativeview.android.internal.NvBoxViews
import io.github.nativeview.host.BackgroundFill
import io.github.nativeview.host.BoxBorders
import io.github.nativeview.host.BoxShapeNative
import io.github.nativeview.host.generated.NvBoxShadowsView
import io.github.nativeview.host.generated.NvTables
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import java.nio.ByteBuffer

/** Robolectric suite for `Visual::border_shape` in Android Views (`NvViewStyle`, `NvBoxDrawable`, `BoxFrameLayout`). */
class NvBorderShapeTest : RendererTestBase() {
    @After
    fun clearBackend() {
        BoxShapeNative.setTestBackend(null)
    }

    @Test
    fun borderShapeAttachesConcaveSafeDrawableSkipsHardwareOutlineAndHitTestsCutout() {
        BoxShapeNative.setTestBackend(ConcaveShape)
        val s = TestScene(frameId = 1, epoch = 1)
            .node(2, 1, 10f, 10f, 100f, 80f)
            .node(3, 2, 10f, 10f, 100f, 80f)
        val vis = s.table(NvTables.Visual.KEY, NvTables.Visual.WORDS)
        s.set(vis, 1, NvTables.Visual.BACKGROUND, 0xFFFFFFFF.toInt())
            .set(vis, 2, NvTables.Visual.BORDER_SHAPE, 40)
            .set(vis, 2, NvTables.Visual.BACKGROUND, 0xFF0000FF.toInt()) // RGBA blue -> red? Wait: RGBA 0xFF0000FF = R=255,A=255 (Red)
            .set(vis, 2, NvTables.Visual.BORDER_COLOR, 0x00FF00FF) // RGBA green
            .set(vis, 2, NvTables.Visual.BORDER_WIDTH, 4f)
            .set(vis, 2, NvTables.Visual.BOX_SHADOWS, 41)
            .set(vis, 2, NvTables.Visual.OVERFLOW_X, NvTables.Values.Overflow.CLIP)
            .set(vis, 2, NvTables.Visual.OVERFLOW_Y, NvTables.Values.Overflow.CLIP)
            .set(vis, 2, NvTables.Visual.OUTLINE_COLOR, 0x0000FFFF)
            .set(vis, 2, NvTables.Visual.OUTLINE_WIDTH, 2f)
            .set(vis, 2, NvTables.Visual.OUTLINE_OFFSET, 2f)
            .set(vis, 3, NvTables.Visual.BACKGROUND, 0xFFFF00FF.toInt())
        val inter = s.table(NvTables.Interaction.KEY, NvTables.Interaction.WORDS)
        s.setEvents(inter, 2, NvTables.Interaction.EVENTS_WORD, 1)

        host.resources[40] = ByteBuffer.wrap(ConcaveShape.BYTES)
        host.resourceKinds[40] = BoxShapeNative.RESOURCE_KIND
        host.resources[41] = ByteBuffer.wrap(
            NvBoxShadowsView.encode(NvBoxShadowsView.BoxShadow(0f, 4f, 6f, 0f, 0x000000AA, false)),
        )
        host.resourceKinds[41] = NvBoxShadowsView.KIND
        apply(s)

        val box = view(s, 2) as NvBoxViews.BoxFrameLayout
        assertTrue("background is NvBoxDrawable", box.background is NvBoxDrawable)
        assertFalse("clipToOutline disabled for concave border_shape", box.clipToOutline)

        // Critical Android concave shadow fix: getOutline MUST return empty (never setPath).
        val bg = box.background as NvBoxDrawable
        bg.setBounds(0, 0, 100, 80)
        val outline = Outline()
        bg.getOutline(outline)
        assertTrue("border_shape drawable outline is empty (no concave hardware elevation)", outline.isEmpty)

        // Render onto Bitmap without throwing (covers BlurMaskFilter outer shadow, fill, inner border, child clip, outline).
        layout(root, 140, 120)
        val bmp = Bitmap.createBitmap(140, 120, Bitmap.Config.ARGB_8888)
        root.draw(Canvas(bmp))
        assertEquals("cutout top-left stays white root background", Color.WHITE, bmp.getPixel(15, 15))

        // Hit-test via BoxFrameLayout.dispatchTouchEvent: inside cutout misses, body hits!
        val cutoutDown = MotionEvent.obtain(0L, 0L, MotionEvent.ACTION_DOWN, 10f, 10f, 0)
        val bodyDown = MotionEvent.obtain(0L, 0L, MotionEvent.ACTION_DOWN, 60f, 50f, 0)
        try {
            assertFalse("touch inside concave cutout misses BoxFrameLayout", box.dispatchTouchEvent(cutoutDown))
            assertTrue("touch inside card body hits BoxFrameLayout", box.dispatchTouchEvent(bodyDown))
        } finally {
            cutoutDown.recycle()
            bodyDown.recycle()
        }

        // Gradient fill update via dirty resource sync re-applies cleanly.
        val grad = BackgroundFill.linear(90f, floatArrayOf(0f, 1f), intArrayOf(0xFF0000FF.toInt(), 0x0000FFFF))
        host.resources[42] = ByteBuffer.wrap(grad.encode())
        host.resourceKinds[42] = BackgroundFill.KIND
        val s2 = TestScene(frameId = 2, epoch = 1)
            .node(2, 1, 10f, 10f, 100f, 80f)
        val vis2 = s2.table(NvTables.Visual.KEY, NvTables.Visual.WORDS)
        s2.set(vis2, 2, NvTables.Visual.BORDER_SHAPE, 40)
            .set(vis2, 2, NvTables.Visual.BACKGROUND_FILL, 42)
        apply(s2)
        val bmp2 = Bitmap.createBitmap(140, 120, Bitmap.Config.ARGB_8888)
        root.draw(Canvas(bmp2))
        assertTrue("gradient border_shape keeps NvBoxDrawable", view(s2, 2).background is NvBoxDrawable)
    }

    @Test
    fun paintViewRoutesCutoutTouchesToChildrenButNotToItself() {
        BoxShapeNative.setTestBackend(ConcaveShape)
        val pv = NvAndroidPaintView(context)
        pv.setBox(NvBoxPainter().apply {
            update(NvBoxOutline.of(ConcaveShape.BYTES, 0f, false, 1f, null), null, 0, BoxBorders.Resolved(), null)
        })
        pv.setOnClickListener {} // clickable: its own onTouchEvent consumes every down it gets
        val childDowns = ArrayList<Pair<Float, Float>>()
        val child = android.view.View(context)
        child.setOnTouchListener { _, ev ->
            if (ev.actionMasked == MotionEvent.ACTION_DOWN) childDowns.add(ev.x to ev.y)
            true
        }
        // Child tucked into the concave top-left cutout `[0..30, 0..30]`.
        pv.addView(child, android.widget.FrameLayout.LayoutParams(20, 20))
        layout(pv, 100, 80)

        fun tap(x: Float, y: Float): Boolean {
            val down = MotionEvent.obtain(0L, 0L, MotionEvent.ACTION_DOWN, x, y, 0)
            val up = MotionEvent.obtain(0L, 10L, MotionEvent.ACTION_UP, x, y, 0)
            try {
                val handled = pv.dispatchTouchEvent(down)
                if (handled) pv.dispatchTouchEvent(up)
                return handled
            } finally {
                down.recycle()
                up.recycle()
            }
        }
        assertTrue("child inside the cutout receives the down", tap(10f, 10f))
        assertEquals(listOf(10f to 10f), childDowns)

        pv.removeView(child)
        assertFalse("bare cutout touch misses the (clickable) paint view itself", tap(10f, 10f))
        assertTrue("body touch hits the paint view", tap(60f, 50f))
        assertTrue("a later body down is not gated by the earlier cutout down", tap(60f, 50f))
    }

    @Test
    fun collapsedBorderShapeHidesClippedChildren() {
        BoxShapeNative.setTestBackend(ConcaveShape)
        val s = TestScene(frameId = 1, epoch = 1)
            .node(2, 1, 0f, 0f, 100f, 60f)
            .node(3, 2, 0f, 0f, 100f, 60f)
        val vis = s.table(NvTables.Visual.KEY, NvTables.Visual.WORDS)
        s.set(vis, 1, NvTables.Visual.BACKGROUND, 0xFFFFFFFF.toInt())
            .set(vis, 2, NvTables.Visual.BORDER_SHAPE, 40)
            .set(vis, 2, NvTables.Visual.BORDER_COLOR, 0x4000FF00) // packed ABGR: translucent green
            .set(vis, 2, NvTables.Visual.BORDER_WIDTH, 30f) // >= min(w, h) / 2
            .set(vis, 2, NvTables.Visual.OVERFLOW_X, NvTables.Values.Overflow.CLIP)
            .set(vis, 2, NvTables.Visual.OVERFLOW_Y, NvTables.Values.Overflow.CLIP)
            .set(vis, 3, NvTables.Visual.BACKGROUND, 0xFF00FFFF.toInt()) // packed ABGR: yellow
        host.resources[40] = ByteBuffer.wrap(ConcaveShape.BYTES)
        host.resourceKinds[40] = BoxShapeNative.RESOURCE_KIND
        apply(s)
        layout(root, 120, 80)
        val bmp = Bitmap.createBitmap(120, 80, Bitmap.Config.ARGB_8888)
        root.draw(Canvas(bmp))
        // White under the translucent border keeps blue; the yellow child (blue 0) must not show.
        for (x in 0 until 100) for (y in 0 until 60) {
            assertTrue("no yellow child pixel at ($x, $y)", Color.blue(bmp.getPixel(x, y)) > 100)
        }
    }

    @Test
    fun boxShapePathFillRuleSelectsWindingVsEvenOdd() {
        BoxShapeNative.setTestBackend(ConcaveShape)
        fun encodeStar(nonZero: Boolean): ByteArray {
            val pts = arrayOf(50f to 0f, 80f to 100f, 0f to 38f, 100f to 38f, 20f to 100f)
            val buf = ByteBuffer.allocate((2 + pts.size * 5 + 1) * 4).order(java.nio.ByteOrder.LITTLE_ENDIAN)
            buf.putInt(if (nonZero) BoxShapeNative.TAG_PATH_NONZERO else 7)
            buf.putInt(pts.size + 1)
            pts.forEachIndexed { idx, (x, y) ->
                buf.putInt(if (idx == 0) 0 else 1)
                buf.putFloat(0f); buf.putFloat(x)
                buf.putFloat(0f); buf.putFloat(y)
            }
            buf.putInt(4) // CMD_CLOSE
            return buf.array()
        }

        val nz = encodeStar(true)
        val eo = encodeStar(false)
        assertTrue(BoxShapeNative.isNonZeroFillRule(nz))
        assertFalse(BoxShapeNative.isNonZeroFillRule(eo))
        assertTrue(BoxShapeNative.isNonZeroFillRule(ByteBuffer.wrap(nz)))
        assertFalse(BoxShapeNative.isNonZeroFillRule(ByteBuffer.wrap(eo)))

        val path = android.graphics.Path()
        assertTrue(io.github.nativeview.android.internal.NvBoxContour.shapePath(path, nz, 0f, 0f, 100f, 100f, 0f, 1f))
        assertEquals(android.graphics.Path.FillType.WINDING, path.fillType)

        assertTrue(io.github.nativeview.android.internal.NvBoxContour.shapePath(path, eo, 0f, 0f, 100f, 100f, 0f, 1f))
        assertEquals(android.graphics.Path.FillType.EVEN_ODD, path.fillType)
    }
}
