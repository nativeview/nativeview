package io.github.nativeview.android

import android.view.View
import android.widget.FrameLayout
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
}
