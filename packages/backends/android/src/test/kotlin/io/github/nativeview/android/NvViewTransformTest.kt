package io.github.nativeview.android

import android.view.MotionEvent
import android.view.View
import android.widget.FrameLayout
import io.github.nativeview.android.internal.NvBoxViews
import io.github.nativeview.android.internal.NvViewTransform
import io.github.nativeview.host.PackedTable
import io.github.nativeview.host.Transform2D
import io.github.nativeview.host.generated.NvTables
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/**
 * `nv.transform` on Android Views (density 2): translations scale to px, the pivot is
 * `origin * size` in px, rotation is clockwise degrees, a sheared transform (non-uniform scale
 * with a rotation) paints the exact reference matrix through the animation matrix, and an
 * identity or detached row resets every property.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class NvViewTransformTest {
    private val context = RuntimeEnvironment.getApplication()
    private val root = FrameLayout(context)
    private val renderer = NvSceneRenderer(context, root, 2f)
    private val host = FakeFrameHost()

    private fun scene(frameId: Long, block: TestScene.(PackedTable) -> Unit): TestScene {
        val s = TestScene(frameId = frameId)
            .node(2, 1, 0f, 0f, 320f, 240f)
            .node(3, 2, 40f, 40f, 80f, 40f)
            .node(4, 2, 200f, 40f, 40f, 40f)
            .node(5, 2, 40f, 150f, 40f, 40f)
            .node(6, 2, 200f, 150f, 60f, 20f)
        s.block(s.table(NvTables.Transform.KEY, NvTables.Transform.WORDS))
        return s
    }

    private fun TestScene.transform(
        t: PackedTable, index: Int,
        tx: Float = 0f, ty: Float = 0f, sx: Float = 1f, sy: Float = 1f, deg: Float = 0f, ox: Float = 0.5f, oy: Float = 0.5f,
    ) {
        set(t, index, NvTables.Transform.TRANSLATE_X, tx).set(t, index, NvTables.Transform.TRANSLATE_Y, ty)
        set(t, index, NvTables.Transform.SCALE_X, sx).set(t, index, NvTables.Transform.SCALE_Y, sy)
        set(t, index, NvTables.Transform.ROTATE_DEG, deg)
        set(t, index, NvTables.Transform.ORIGIN_X, ox).set(t, index, NvTables.Transform.ORIGIN_Y, oy)
    }

    @Test
    fun paintsTheReferenceMatrixAndResetsToIdentity() {
        val s = scene(1L) { t ->
            transform(t, 3, deg = 90f)
            transform(t, 4, sx = 2f, sy = 2f, ox = 0f, oy = 0f)
            transform(t, 5, tx = 100f, ty = 10f, sy = 0.5f, oy = 1f)
            transform(t, 6, sx = 2f, sy = 1f, deg = 90f, ox = 0f, oy = 0f)
        }
        renderer.apply(s.reader(), host)
        val spin = renderer.viewOf(s.id(3))!!
        assertEquals(90f, spin.rotation, 0f)
        assertEquals(80f, spin.pivotX, 0f)  // 0.5 * 160 px
        assertEquals(40f, spin.pivotY, 0f)  // 0.5 * 80 px
        val scaled = renderer.viewOf(s.id(4))!!
        assertEquals(2f, scaled.scaleX, 0f)
        assertEquals(2f, scaled.scaleY, 0f)
        assertEquals(0f, scaled.pivotX, 0f)
        assertEquals(0f, scaled.pivotY, 0f)
        val moved = renderer.viewOf(s.id(5))!!
        assertEquals(200f, moved.translationX, 0f)  // 100 dp at density 2
        assertEquals(20f, moved.translationY, 0f)
        assertEquals(0.5f, moved.scaleY, 0f)
        assertEquals(80f, moved.pivotY, 0f)  // the bottom edge of 80 px
        assertNull(moved.animationMatrix)

        // scale(2, 1) rotate(90deg): `S * R` shears, so the exact matrix goes to the render node.
        val sheared = renderer.viewOf(s.id(6))!!
        assertEquals(0f, sheared.rotation, 0f)
        assertEquals(1f, sheared.scaleX, 0f)
        val values = FloatArray(9)
        assertNotNull(sheared.animationMatrix)
        sheared.animationMatrix!!.getValues(values)
        // `[a c tx; b d ty]` with a = 0, b = 1, c = -2, d = 0 about the top-left corner.
        assertArrayEquals(floatArrayOf(0f, -2f, 0f, 1f, 0f, 0f, 0f, 0f, 1f), values, 1e-5f)

        // Identity rows and detached rows reset every channel.
        val reset = scene(2L) { t -> transform(t, 3); transform(t, 4) }
        renderer.apply(reset.reader(), host)
        for (i in 3..6) {
            val v = renderer.viewOf(reset.id(i))!!
            assertEquals(0f, v.translationX, 0f)
            assertEquals(0f, v.translationY, 0f)
            assertEquals(1f, v.scaleX, 0f)
            assertEquals(1f, v.scaleY, 0f)
            assertEquals(0f, v.rotation, 0f)
            assertNull(v.animationMatrix)
        }
    }

    @Test
    fun theOriginFollowsALayoutResize() {
        val s = scene(1L) { t -> transform(t, 3, sx = 0.5f, sy = 0.5f, ox = 1f, oy = 1f) }
        renderer.apply(s.reader(), host)
        val v = renderer.viewOf(s.id(3))!!
        assertEquals(160f, v.pivotX, 0f)
        val resized = TestScene(frameId = 2L)
            .node(2, 1, 0f, 0f, 320f, 240f)
            .node(3, 2, 40f, 40f, 100f, 60f)
            .node(4, 2, 200f, 40f, 40f, 40f)
            .node(5, 2, 40f, 150f, 40f, 40f)
            .node(6, 2, 200f, 150f, 60f, 20f)
        resized.transform(resized.table(NvTables.Transform.KEY, NvTables.Transform.WORDS), 3, sx = 0.5f, sy = 0.5f, ox = 1f, oy = 1f)
        renderer.apply(resized.reader(), host)
        assertEquals(200f, v.pivotX, 0f)
        assertEquals(120f, v.pivotY, 0f)
    }

    @Test
    fun untransformedViewsKeepTheDefaultPivot() {
        val s = scene(1L) { t ->
            transform(t, 3, deg = 45f, ox = 0f, oy = 0f)
            transform(t, 4)
            transform(t, 6, sx = 2f, sy = 1f, deg = 90f)
        }
        renderer.apply(s.reader(), host)
        assertTrue(renderer.viewOf(s.id(3))!!.isPivotSet)
        // No row, an identity row and the animation-matrix path never pin a pivot.
        for (i in intArrayOf(2, 4, 5, 6)) assertFalse("node $i", renderer.viewOf(s.id(i))!!.isPivotSet)

        // Dropping the transform restores the center pivot platform animations rely on.
        val reset = scene(2L) { }
        renderer.apply(reset.reader(), host)
        assertFalse(renderer.viewOf(reset.id(3))!!.isPivotSet)
    }

    @Test
    fun aNonFiniteDensityPaintsAtOneToOne() {
        val v = View(context)
        val t = Transform2D().set(5f, 0f, 1f, 1f, 0f, 0.5f, 0.5f)
        for (d in floatArrayOf(0f, -1f, Float.NaN, Float.POSITIVE_INFINITY)) {
            NvViewTransform.apply(v, t, 10, 10, d)
            assertEquals("density $d", 5f, v.translationX, 0f)
        }
        val shear = Transform2D().set(0f, 0f, 2f, 1f, 90f, 0f, 0f)
        NvViewTransform.apply(v, shear, 10, 10, Float.NaN)
        val values = FloatArray(9)
        v.animationMatrix!!.getValues(values)
        for (x in values) assertTrue(x.isFinite())
    }

    @Test
    fun applies3DRotationSignCameraDistanceAndBackfaceCulling() {
        val s = TestScene(frameId = 1L)
            .node(2, 1, 0f, 0f, 320f, 240f)
            .node(3, 2, 20f, 20f, 200f, 120f) // stage with perspective 800
            .node(4, 3, 20f, 20f, 200f, 120f) // tilted card rx=-16, ry=22
            .node(5, 3, 20f, 20f, 200f, 120f) // backface-hidden face at ry=180
        val t = s.table(NvTables.Transform.KEY, NvTables.Transform.WORDS)
        s.transform(t, 3)
        s.transform(t, 4)
        s.transform(t, 5)
        s.set(t, 3, NvTables.Transform.PERSPECTIVE, 800f)
        s.set(t, 4, NvTables.Transform.ROTATE_X, -16f)
            .set(t, 4, NvTables.Transform.ROTATE_Y, 22f)
        s.set(t, 5, NvTables.Transform.ROTATE_Y, 180f)
            .set(t, 5, NvTables.Transform.BACKFACE_VISIBILITY, NvTables.Values.BackfaceVisibility.HIDDEN)
        renderer.apply(s.reader(), host)

        val card = renderer.viewOf(s.id(4))!!
        assertEquals(-16f, card.rotationX, 1e-4f)
        assertEquals(22f, card.rotationY, 1e-4f)
        val dpi = card.resources.displayMetrics.densityDpi.toFloat()
        assertEquals((800f * 2f / 72f) * dpi, card.cameraDistance, 1f)

        val back = renderer.viewOf(s.id(5))!!
        assertEquals(View.INVISIBLE, back.visibility)
        // Even if another pass flips visibility back to VISIBLE, re-applying keeps backface culled.
        back.visibility = View.VISIBLE
        val s2 = TestScene(frameId = 2L)
            .node(2, 1, 0f, 0f, 320f, 240f)
            .node(3, 2, 20f, 20f, 200f, 120f)
            .node(4, 3, 20f, 20f, 200f, 120f)
            .node(5, 3, 20f, 20f, 200f, 120f)
        val t2 = s2.table(NvTables.Transform.KEY, NvTables.Transform.WORDS)
        s2.transform(t2, 3); s2.transform(t2, 4); s2.transform(t2, 5)
        s2.set(t2, 3, NvTables.Transform.PERSPECTIVE, 800f)
        s2.set(t2, 5, NvTables.Transform.ROTATE_Y, 180f)
            .set(t2, 5, NvTables.Transform.BACKFACE_VISIBILITY, NvTables.Values.BackfaceVisibility.HIDDEN)
        renderer.apply(s2.reader(), host)
        assertEquals(View.INVISIBLE, back.visibility)
    }

    @Test
    fun backfaceCulledBoxSkipsTouchDispatchToChildren() {
        val activity = org.robolectric.Robolectric.buildActivity(android.app.Activity::class.java).setup().get()
        val card = NvBoxViews.BoxFrameLayout(activity)
        val frontFace = NvBoxViews.BoxFrameLayout(activity)
        val backFace = NvBoxViews.BoxFrameLayout(activity)
        val frontBtn = FrameLayout(activity)
        val backBtn = FrameLayout(activity)
        var frontClicks = 0
        var backClicks = 0
        frontBtn.setOnClickListener { frontClicks++ }
        backBtn.setOnClickListener { backClicks++ }
        frontFace.addView(frontBtn, FrameLayout.LayoutParams(200, 120))
        backFace.addView(backBtn, FrameLayout.LayoutParams(200, 120))
        card.addView(frontFace, FrameLayout.LayoutParams(200, 120))
        card.addView(backFace, FrameLayout.LayoutParams(200, 120))
        activity.setContentView(card, FrameLayout.LayoutParams(200, 120))
        val specW = View.MeasureSpec.makeMeasureSpec(200, View.MeasureSpec.EXACTLY)
        val specH = View.MeasureSpec.makeMeasureSpec(120, View.MeasureSpec.EXACTLY)
        card.measure(specW, specH)
        card.layout(0, 0, 200, 120)

        val identity = Transform2D()
        val flipped = Transform2D().apply { rotateY = 180f }

        // 0 deg: front visible, back culled -> tap must hit frontBtn, never backBtn.
        NvViewTransform.apply(frontFace, identity, 200, 120, 1f, 900f, false, null)
        NvViewTransform.apply(backFace, flipped, 200, 120, 1f, 900f, true, null)
        backFace.visibility = View.INVISIBLE
        val down1 = MotionEvent.obtain(0L, 0L, MotionEvent.ACTION_DOWN, 100f, 60f, 0)
        val up1 = MotionEvent.obtain(0L, 10L, MotionEvent.ACTION_UP, 100f, 60f, 0)
        assertTrue(card.dispatchTouchEvent(down1))
        assertTrue(card.dispatchTouchEvent(up1))
        down1.recycle(); up1.recycle()
        org.robolectric.shadows.ShadowLooper.idleMainLooper()
        assertEquals(1, frontClicks)
        assertEquals(0, backClicks)

        // 180 deg: front culled, back visible -> tap must hit backBtn, never frontBtn.
        NvViewTransform.apply(frontFace, identity, 200, 120, 1f, 900f, true, null)
        frontFace.visibility = View.INVISIBLE
        NvViewTransform.apply(backFace, flipped, 200, 120, 1f, 900f, false, null)
        backFace.visibility = View.VISIBLE
        val down2 = MotionEvent.obtain(20L, 20L, MotionEvent.ACTION_DOWN, 100f, 60f, 0)
        val up2 = MotionEvent.obtain(20L, 30L, MotionEvent.ACTION_UP, 100f, 60f, 0)
        assertTrue(card.dispatchTouchEvent(down2))
        assertTrue(card.dispatchTouchEvent(up2))
        down2.recycle(); up2.recycle()
        org.robolectric.shadows.ShadowLooper.idleMainLooper()
        assertEquals(1, frontClicks)
        assertEquals(1, backClicks)
    }
}
