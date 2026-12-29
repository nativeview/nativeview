package io.github.nativeview.android

import android.view.MotionEvent
import android.view.View
import android.view.ViewGroup
import android.widget.FrameLayout
import io.github.nativeview.android.internal.NvBoxViews
import io.github.nativeview.android.internal.NvTransformMatrix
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
        tx: Float = 0f, ty: Float = 0f, sx: Float = 1f, sy: Float = 1f, deg: Float = 0f,
        ox: Float = 0.5f, oy: Float = 0.5f, pox: Float = 0.5f, poy: Float = 0.5f,
    ) {
        set(t, index, NvTables.Transform.TRANSLATE_X, tx).set(t, index, NvTables.Transform.TRANSLATE_Y, ty)
        set(t, index, NvTables.Transform.SCALE_X, sx).set(t, index, NvTables.Transform.SCALE_Y, sy)
        set(t, index, NvTables.Transform.ROTATE_DEG, deg)
        set(t, index, NvTables.Transform.ORIGIN_X, ox).set(t, index, NvTables.Transform.ORIGIN_Y, oy)
        set(t, index, NvTables.Transform.PERSPECTIVE_ORIGIN_X, pox).set(t, index, NvTables.Transform.PERSPECTIVE_ORIGIN_Y, poy)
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

    @Test
    fun translateZUnderStagePerspectiveOriginScalesThroughMatrixMatchesHitTestingAndClearsOnRemoval() {
        val zOnly = Transform2D().apply { translateZ = 200f }
        assertFalse("translateZ without perspective needs no matrix", NvTransformMatrix.isNeeded(zOnly, 0f))
        assertTrue("translateZ with inherited perspective needs matrix", NvTransformMatrix.isNeeded(zOnly, 800f))
        assertEquals(800f / 600f, NvTransformMatrix.purePerspectiveScale(zOnly, 800f), 1e-5f)
        // Unified near-eye cutoff across perspectiveZScale, purePerspectiveScale, and resolve.
        val nearEye = Transform2D().apply { translateZ = 800f - 800f * 0.5e-6f }
        assertEquals(0f, NvTransformMatrix.perspectiveZScale(nearEye.translateZ, 800f), 1e-6f)
        assertEquals(0f, NvTransformMatrix.purePerspectiveScale(nearEye, 800f), 1e-6f)

        // Stage (0,0,360,200) with custom perspective_origin=(0.25, 0.5) => stage origin (90, 100).
        // Nested preserve-3d wrapper (node 4) wraps off-center child (node 5 at 150,60 80x80, translateZ=+200).
        // Child-local stage origin = (90-150, 100-60) = (-60, 40). s = 4/3 => x' in [150 + (-60 + 4/3*60), ...] = [170, 276.67].
        val s1 = TestScene(frameId = 1L)
            .node(2, 1, 0f, 0f, 360f, 200f)
            .node(3, 2, 0f, 0f, 360f, 200f) // stage: perspective 800, origin (0.25, 0.5)
            .node(4, 3, 0f, 0f, 360f, 200f) // nested preserve-3d wrapper
            .node(5, 4, 150f, 60f, 80f, 80f) // off-center child with translateZ = +200
            .node(6, 3, 220f, 60f, 80f, 80f) // direct child with translateZ = -800
        val t1 = s1.table(NvTables.Transform.KEY, NvTables.Transform.WORDS)
        s1.transform(t1, 3); s1.transform(t1, 4); s1.transform(t1, 5); s1.transform(t1, 6)
        s1.set(t1, 3, NvTables.Transform.PERSPECTIVE, 800f)
            .set(t1, 3, NvTables.Transform.PERSPECTIVE_ORIGIN_X, 0.25f)
            .set(t1, 3, NvTables.Transform.PERSPECTIVE_ORIGIN_Y, 0.5f)
        s1.set(t1, 4, NvTables.Transform.TRANSFORM_STYLE, NvTables.Values.TransformStyle.PRESERVE3D)
        s1.set(t1, 5, NvTables.Transform.TRANSLATE_Z, 200f)
        s1.set(t1, 6, NvTables.Transform.TRANSLATE_Z, -800f)
        renderer.apply(s1.reader(), host)

        val nestedChild = renderer.viewOf(s1.id(5))!!
        val nestedMat = nestedChild.animationMatrix
        assertNotNull("off-center child through preserve-3d routes through NvTransformMatrix", nestedMat)
        // Renderer uses density=2f: 80x80 dp box is 160x160 px; local stage origin (-60, 40) dp = (-120, 80) px.
        // Under s=4/3: x=0px -> 40px, x=160px -> 253.333px, y=80px -> 80px.
        val pt = floatArrayOf(0f, 80f, 160f, 80f)
        nestedMat!!.mapPoints(pt)
        assertEquals(40f, pt[0], 0.05f)
        assertEquals(80f, pt[1], 0.05f)
        assertEquals(253.333f, pt[2], 0.05f)

        // Behind-eye projective unprojection rejection matching Rust mat4.rs:264-272:
        // Steep rotateY=85deg under tight perspective=100dp on a 200x100 box puts local x=-200 behind eye (w_fwd <= 0).
        val tilted = Transform2D().apply { rotateY = 85f; perspective = 100f }
        val tiltMat = NvTransformMatrix().resolve(tilted, 0f, false, 0f, 0f, 200f, 100f, 1f)
        val tiltInv = android.graphics.Matrix()
        assertTrue(tiltMat.invert(tiltInv))
        val tiltFwd = FloatArray(9)
        tiltMat.getValues(tiltFwd)
        // Screen point far to the side that algebraically inverts to a behind-eye plane point (w_fwd <= 0):
        val behindScreen = floatArrayOf(-300f, 50f)
        tiltMat.mapPoints(behindScreen)
        val outBehind = FloatArray(2)
        // Verify a forward point whose w_fwd < 0 is rejected by unprojectPoint while center (w_fwd = 1) succeeds.
        assertTrue(NvTransformMatrix.unprojectPoint(tiltFwd, tiltInv, 100f, 50f, outBehind))
        val wBehind = tiltFwd[android.graphics.Matrix.MPERSP_0] * (-300f) +
            tiltFwd[android.graphics.Matrix.MPERSP_1] * 50f + tiltFwd[android.graphics.Matrix.MPERSP_2]
        assertTrue("test point must actually lie behind the eye (w_fwd=$wBehind)", wBehind <= 0f)
        assertFalse(
            "behind-eye projective point must be rejected",
            NvTransformMatrix.unprojectPoint(tiltFwd, tiltInv, behindScreen[0], behindScreen[1], outBehind),
        )

        val far = renderer.viewOf(s1.id(6))!!
        assertNotNull(far.animationMatrix)

        // Delta frame removing stage perspective (800 -> 0) with ONLY stage node 3 dirty:
        // clean descendants (nodes 5 and 6) MUST clear their perspective matrices!
        val s2 = TestScene(frameId = 2L)
            .node(2, 1, 0f, 0f, 360f, 200f)
            .node(3, 2, 0f, 0f, 360f, 200f)
            .node(4, 3, 0f, 0f, 360f, 200f)
            .node(5, 4, 150f, 60f, 80f, 80f)
            .node(6, 3, 220f, 60f, 80f, 80f)
        val t2 = s2.table(NvTables.Transform.KEY, NvTables.Transform.WORDS)
        s2.transform(t2, 3); s2.transform(t2, 4); s2.transform(t2, 5); s2.transform(t2, 6)
        s2.set(t2, 3, NvTables.Transform.PERSPECTIVE, 0f)
        s2.set(t2, 4, NvTables.Transform.TRANSFORM_STYLE, NvTables.Values.TransformStyle.PRESERVE3D)
        s2.set(t2, 5, NvTables.Transform.TRANSLATE_Z, 200f)
        s2.set(t2, 6, NvTables.Transform.TRANSLATE_Z, -800f)
        s2.dirty = intArrayOf(3)
        renderer.apply(s2.reader(), host)
        assertNull("removing stage perspective clears nested preserve-3d child matrix", nestedChild.animationMatrix)
        assertNull("removing stage perspective clears direct child matrix", far.animationMatrix)

        // Hit-testing on BoxFrameLayout must match painted stage-perspective-origin geometry!
        // Stage width 360, origin (180, 100); nearBtn at (60, 60, 80x80) => local stage origin (120, 40) => painted x in [20, 126.7].
        // farBtn at (220, 60, 80x80) => local stage origin (-40, 40) => painted x in [200, 240].
        val activity = org.robolectric.Robolectric.buildActivity(android.app.Activity::class.java).setup().get()
        val stage = NvBoxViews.BoxFrameLayout(activity)
        val nearBtn = NvBoxViews.BoxFrameLayout(activity)
        val farBtn = NvBoxViews.BoxFrameLayout(activity)
        var nearClicks = 0
        var farClicks = 0
        nearBtn.setOnClickListener { nearClicks++ }
        farBtn.setOnClickListener { farClicks++ }
        stage.addView(nearBtn, FrameLayout.LayoutParams(80, 80).apply { leftMargin = 60; topMargin = 60 })
        stage.addView(farBtn, FrameLayout.LayoutParams(80, 80).apply { leftMargin = 220; topMargin = 60 })
        activity.setContentView(stage, FrameLayout.LayoutParams(360, 200))
        stage.measure(
            View.MeasureSpec.makeMeasureSpec(360, View.MeasureSpec.EXACTLY),
            View.MeasureSpec.makeMeasureSpec(200, View.MeasureSpec.EXACTLY),
        )
        stage.layout(0, 0, 360, 200)

        NvViewTransform.apply(nearBtn, Transform2D().apply { translateZ = 200f }, 80, 80, 1f, 800f, true, 120f, 40f, false, null)
        NvViewTransform.apply(farBtn, Transform2D().apply { translateZ = -800f }, 80, 80, 1f, 800f, true, -40f, 40f, false, null)

        fun tap(x: Float, y: Float) {
            val down = MotionEvent.obtain(0L, 0L, MotionEvent.ACTION_DOWN, x, y, 0)
            val up = MotionEvent.obtain(0L, 10L, MotionEvent.ACTION_UP, x, y, 0)
            stage.dispatchTouchEvent(down)
            stage.dispatchTouchEvent(up)
            down.recycle(); up.recycle()
            org.robolectric.shadows.ShadowLooper.idleMainLooper()
        }

        // Painted nearBtn spans x=20..126.7 (shifted left toward stage origin 180):
        tap(30f, 100f)
        assertEquals("enlarged left band inside 20..126.7 hits nearBtn", 1, nearClicks)
        tap(134f, 100f)
        assertEquals("right layout band outside 20..126.7 misses nearBtn", 1, nearClicks)
        // Painted farBtn spans x=200..240 (pulled left toward stage origin 180):
        tap(210f, 100f)
        assertEquals("pulled-left painted band 200..240 hits farBtn", 1, farClicks)
        tap(260f, 100f)
        assertEquals("right layout band outside 200..240 misses farBtn", 1, farClicks)
        // Behind/at eye (translateZ >= perspective) -> zero scale, unhittable.
        NvViewTransform.apply(farBtn, Transform2D().apply { translateZ = 800f }, 80, 80, 1f, 800f, true, -40f, 40f, false, null)
        tap(210f, 100f)
        assertEquals(1, farClicks)
    }

    @Test
    @Config(sdk = [28])
    fun api28ProjectsTranslateZScaleEvenWhenCombinedWithRotateY() {
        val v = FrameLayout(RuntimeEnvironment.getApplication())
        val tf = Transform2D().apply { translateZ = 200f; rotateY = 20f }
        NvViewTransform.apply(v, tf, 80, 80, 1f, 800f, true, 120f, 40f, false, null)
        assertEquals(800f / 600f, v.scaleX, 1e-4f)
        assertEquals(800f / 600f, v.scaleY, 1e-4f)
        assertEquals(20f, v.rotationY, 1e-4f)
        // Stage-origin shift: (4/3 - 1) * (40 - 120) = -26.67.
        assertEquals(-26.667f, v.translationX, 0.05f)
    }

    @Test
    fun shearedMatrixTouchDispatchPointerNoneAndNativePointerHitTesting() {
        val activity = org.robolectric.Robolectric.buildActivity(android.app.Activity::class.java).setup().get()
        val stage = NvBoxViews.BoxFrameLayout(activity)
        val sheared = NvBoxViews.BoxFrameLayout(activity)
        val btn = NvBoxViews.BoxFrameLayout(activity)
        var clicks = 0
        val received = mutableListOf<Pair<Float, Float>>()
        btn.setOnTouchListener { _, ev ->
            if (ev.actionMasked == MotionEvent.ACTION_DOWN) received.add(ev.x to ev.y)
            false
        }
        btn.setOnClickListener { clicks++ }
        // sheared at (100, 100), 60x20; btn fills (0, 0, 60, 20) inside sheared.
        // S(2, 1) * R(90deg) about (0, 0): M = [0 -2 0; 1 0 0], so (lx, ly) -> (-2*ly, lx).
        // Painted rect in stage: x in [60, 100], y in [100, 160].
        // Stale layout rect in stage: x in [100, 160], y in [100, 120].
        sheared.addView(btn, FrameLayout.LayoutParams(60, 20))
        stage.addView(sheared, FrameLayout.LayoutParams(60, 20).apply { leftMargin = 100; topMargin = 100 })
        activity.setContentView(stage, FrameLayout.LayoutParams(320, 240))
        stage.measure(
            View.MeasureSpec.makeMeasureSpec(320, View.MeasureSpec.EXACTLY),
            View.MeasureSpec.makeMeasureSpec(240, View.MeasureSpec.EXACTLY),
        )
        stage.layout(0, 0, 320, 240)

        val shearTf = Transform2D().set(0f, 0f, 2f, 1f, 90f, 0f, 0f)
        NvViewTransform.apply(sheared, shearTf, 60, 20, 1f)
        assertNotNull("sheared S*R uses animationMatrix", sheared.animationMatrix)

        fun tap(x: Float, y: Float) {
            val down = MotionEvent.obtain(0L, 0L, MotionEvent.ACTION_DOWN, x, y, 0)
            val up = MotionEvent.obtain(0L, 10L, MotionEvent.ACTION_UP, x, y, 0)
            stage.dispatchTouchEvent(down)
            stage.dispatchTouchEvent(up)
            down.recycle(); up.recycle()
            org.robolectric.shadows.ShadowLooper.idleMainLooper()
        }

        // Painted point (80, 130) => relative to (100,100) is (-20, 30) => local (30, 10) inside 60x20!
        tap(80f, 130f)
        assertEquals("sheared painted hit clicks btn", 1, clicks)
        assertEquals(1, received.size)
        assertEquals(30f, received[0].first, 0.25f)
        assertEquals(10f, received[0].second, 0.25f)

        // Stale untransformed layout box (130, 110) must MISS!
        tap(130f, 110f)
        assertEquals("stale layout box misses", 1, clicks)

        // dispatchPointerNoneGroup routes full DOWN -> MOVE -> UP (and CANCEL) through sheared inverse matrix.
        val movedLocal = mutableListOf<Pair<Float, Float>>()
        var noneClicks = 0
        val dragChild = NvBoxViews.BoxFrameLayout(activity).apply {
            setOnTouchListener { _, ev ->
                if (ev.actionMasked == MotionEvent.ACTION_MOVE) movedLocal.add(ev.x to ev.y)
                false
            }
            setOnClickListener { noneClicks++ }
        }
        sheared.removeAllViews()
        sheared.addView(dragChild, FrameLayout.LayoutParams(60, 20))
        stage.measure(
            View.MeasureSpec.makeMeasureSpec(320, View.MeasureSpec.EXACTLY),
            View.MeasureSpec.makeMeasureSpec(240, View.MeasureSpec.EXACTLY),
        )
        stage.layout(0, 0, 320, 240)
        val downNone = MotionEvent.obtain(0L, 0L, MotionEvent.ACTION_DOWN, 80f, 130f, 0)
        val moveNone = MotionEvent.obtain(0L, 5L, MotionEvent.ACTION_MOVE, 84f, 135f, 0)
        val upNone = MotionEvent.obtain(0L, 10L, MotionEvent.ACTION_UP, 84f, 135f, 0)
        assertTrue("pointer-events:none group hits sheared painted DOWN", NvBoxViews.dispatchPointerNoneGroup(stage, downNone))
        assertTrue("pointer-events:none group forwards sheared MOVE", NvBoxViews.dispatchPointerNoneGroup(stage, moveNone))
        assertTrue("pointer-events:none group forwards sheared UP", NvBoxViews.dispatchPointerNoneGroup(stage, upNone))
        downNone.recycle(); moveNone.recycle(); upNone.recycle()
        org.robolectric.shadows.ShadowLooper.idleMainLooper()
        assertEquals("pointer-events:none full DOWN->MOVE->UP triggers click", 1, noneClicks)
        assertEquals(1, movedLocal.size)
        // Painted (84, 135) relative to (100, 100) is (-16, 35) -> local (35, 8) under M = [0 -2; 1 0].
        assertEquals(35f, movedLocal[0].first, 0.25f)
        assertEquals(8f, movedLocal[0].second, 0.25f)
        // Stale untransformed layout box misses, and subsequent MOVE without DOWN returns false.
        val downMiss = MotionEvent.obtain(0L, 0L, MotionEvent.ACTION_DOWN, 130f, 110f, 0)
        assertFalse("pointer-events:none group misses stale layout box", NvBoxViews.dispatchPointerNoneGroup(stage, downMiss))
        downMiss.recycle()
        val strayMove = MotionEvent.obtain(0L, 15L, MotionEvent.ACTION_MOVE, 80f, 130f, 0)
        assertFalse("pointer-events:none stray MOVE after UP returns false", NvBoxViews.dispatchPointerNoneGroup(stage, strayMove))
        strayMove.recycle()

        // NvComponentSync.ownsNativePointerAt follows sheared S*R ancestor transforms too.
        val compRoot = FrameLayout(activity)
        val compRenderer = NvSceneRenderer(activity, compRoot, 1f)
        val compKey = io.github.nativeview.host.Key64.of("nv.test.sheared_native")
        compRenderer.components().register(object : NvAndroidNativeViewComponent {
            override fun tableKey() = compKey
            override fun ownsNativePointer(view: View, subtag: Int) = true
            override fun mount(
                context: android.content.Context,
                nodeId: Int,
                subtag: Int,
                scene: io.github.nativeview.host.SceneReader,
                table: io.github.nativeview.host.TableReader,
                surface: io.github.nativeview.host.FrameHost,
                density: Float,
            ): View = View(context)
            override fun sync(
                view: View,
                nodeId: Int,
                scene: io.github.nativeview.host.SceneReader,
                table: io.github.nativeview.host.TableReader,
                surface: io.github.nativeview.host.FrameHost,
                density: Float,
                full: Boolean,
            ) {}
            override fun unmount(view: View, nodeId: Int) {}
            override fun clear() {}
        })
        val cs = TestScene(frameId = 1L)
            .node(2, 1, 0f, 0f, 320f, 240f)
            .node(3, 2, 100f, 100f, 60f, 20f)
            .node(4, 3, 100f, 100f, 60f, 20f)
        val ct = cs.table(NvTables.Transform.KEY, NvTables.Transform.WORDS)
        cs.transform(ct, 3, sx = 2f, sy = 1f, deg = 90f, ox = 0f, oy = 0f)
        val compTab = cs.table(compKey, 1)
        cs.set(compTab, 4, io.github.nativeview.host.FieldSpec(0, 0, 1, io.github.nativeview.host.FieldKind.U32), 1)
            .primary(4, 1)
        compRenderer.apply(cs.reader(), host)
        compRoot.measure(
            View.MeasureSpec.makeMeasureSpec(320, View.MeasureSpec.EXACTLY),
            View.MeasureSpec.makeMeasureSpec(240, View.MeasureSpec.EXACTLY),
        )
        compRoot.layout(0, 0, 320, 240)
        val contentLayer = compRoot.getChildAt(0) as android.view.ViewGroup
        val overlayLayer = compRoot.getChildAt(compRoot.childCount - 1) as android.view.ViewGroup
        assertTrue(
            "ownsNativePointerAt hits painted sheared native control",
            NvComponentSync.ownsNativePointerAt(compRenderer, overlayLayer, contentLayer, 80f, 130f),
        )
        assertFalse(
            "ownsNativePointerAt misses stale untransformed layout box",
            NvComponentSync.ownsNativePointerAt(compRenderer, overlayLayer, contentLayer, 130f, 110f),
        )
    }

    @Test
    fun crossParentZIndexPromotionRespectsStackingContextAndClipBoundaries() {
        val activity = org.robolectric.Robolectric.buildActivity(android.app.Activity::class.java).setup().get()
        val zRoot = FrameLayout(activity)
        val zRenderer = NvSceneRenderer(activity, zRoot, 1f)
        // Root(1) -> TabBar(2, isolate) -> [Tab0(3) -> Label0(4, z=1), Tab1(5) -> [Pill(6, tx=-100), Label1(7, z=1)]],
        // ScWrap(8, opacity=0.5) -> Trapped(9, z=5), ClipWrap(10, overflow=hidden) -> Clipped(11, z=3).
        fun buildScene(frameId: Long, label0Z: Int?): TestScene {
            val s = TestScene(capacity = 14, frameId = frameId)
                .node(2, 1, 20f, 20f, 200f, 40f)
                .node(3, 2, 20f, 20f, 100f, 40f)
                .node(4, 3, 30f, 25f, 80f, 30f)
                .node(5, 2, 120f, 20f, 100f, 40f)
                .node(6, 5, 120f, 20f, 100f, 40f)
                .node(7, 5, 130f, 25f, 80f, 30f)
                .node(8, 1, 20f, 80f, 80f, 40f)
                .node(9, 8, 30f, 85f, 60f, 30f)
                .node(10, 1, 120f, 80f, 80f, 40f)
                .node(11, 10, 130f, 85f, 60f, 30f)
            val v = s.table(NvTables.Visual.KEY, NvTables.Visual.WORDS)
            s.set(v, 2, NvTables.Visual.ISOLATION, NvTables.Values.Isolation.ISOLATE)
            if (label0Z != null) s.set(v, 4, NvTables.Visual.Z_INDEX, label0Z)
            s.set(v, 7, NvTables.Visual.Z_INDEX, 1)
            s.set(v, 8, NvTables.Visual.OPACITY, 0.5f)
            s.set(v, 9, NvTables.Visual.Z_INDEX, 5)
            s.set(v, 10, NvTables.Visual.OVERFLOW_X, NvTables.Values.Overflow.HIDDEN)
            s.set(v, 11, NvTables.Visual.Z_INDEX, 3)
            val t = s.table(NvTables.Transform.KEY, NvTables.Transform.WORDS)
            s.transform(t, 6, tx = -100f)
            return s
        }
        val s1 = buildScene(1L, 1)
        zRenderer.apply(s1.reader(), host)
        val tabBar = zRenderer.viewOf(s1.id(2)) as ViewGroup
        val tab0 = zRenderer.viewOf(s1.id(3)) as ViewGroup
        val label0 = zRenderer.viewOf(s1.id(4))!!
        val tab1 = zRenderer.viewOf(s1.id(5))!!
        val label1 = zRenderer.viewOf(s1.id(7))!!
        val scWrap = zRenderer.viewOf(s1.id(8))!!
        val trapped = zRenderer.viewOf(s1.id(9))!!
        val clipWrap = zRenderer.viewOf(s1.id(10))!!
        val clipped = zRenderer.viewOf(s1.id(11))!!
        assertEquals("Label0 promoted into TabBar", tabBar, label0.parent)
        assertEquals("Label1 promoted into TabBar", tabBar, label1.parent)
        assertEquals("Real SC traps z=5", scWrap, trapped.parent)
        assertEquals("Overflow clip stops promotion", clipWrap, clipped.parent)
        assertTrue(tabBar.indexOfChild(label0) > tabBar.indexOfChild(tab1))
        assertTrue(tabBar.indexOfChild(label1) > tabBar.indexOfChild(label0))
        // Un-promoting: clearing Label0's z_index restores it to Tab0.
        zRenderer.apply(buildScene(2L, null).reader(), host)
        assertEquals("Label0 un-promoted back to Tab0", tab0, label0.parent)
    }
}
