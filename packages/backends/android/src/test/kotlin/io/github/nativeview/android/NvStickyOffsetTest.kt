package io.github.nativeview.android

import android.app.Activity
import android.view.View
import android.widget.FrameLayout
import android.widget.HorizontalScrollView
import io.github.nativeview.android.internal.NvViewNode
import io.github.nativeview.host.PackedSceneBuilder
import io.github.nativeview.host.SceneReader
import io.github.nativeview.host.SceneSemantics
import io.github.nativeview.host.StickyPosition
import io.github.nativeview.host.generated.NvAbi
import io.github.nativeview.host.generated.NvRuntimeAbi
import io.github.nativeview.host.generated.NvTables
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner

/** Robolectric unit tests for scroll-clamped {@code Position::Sticky} on Android Views. */
@RunWith(RobolectricTestRunner::class)
class NvStickyOffsetTest {
    private fun lengthPoints(px: Float): Int =
        (java.lang.Float.floatToRawIntBits(px) and NvAbi.LENGTH_TAG_MASK.inv()) or NvAbi.LENGTH_TAG_POINTS

    @Test
    fun stickyHeaderTracksScrollReconcilesRelayoutClampsAndResetsOnRemoval() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        val host = FrameLayout(activity)
        val b = PackedSceneBuilder(12, 1L, 1)
        b.rect(1, 0f, 0f, 300f, 200f)
        b.node(2, 1, 0f, 0f, 300f, 200f)
        b.node(3, 2, 0f, 0f, 300f, 600f)
        b.node(4, 3, 0f, 0f, 300f, 180f) // A (top: 0)
        b.node(5, 4, 0f, 0f, 300f, 160f) // AutoMid (all-auto sticky!)
        b.node(6, 5, 0f, 10f, 300f, 120f) // B (top: 20)
        b.node(7, 6, 0f, 20f, 300f, 30f) // C (top: 45)
        b.table(NvTables.Scroll.KEY, 1, NvTables.Scroll.WORDS, NvTables.Scroll.DENSE)
            .withDefaults(NvTables.Scroll.defaults())
            .set(2, NvTables.Scroll.AXES, NvTables.Values.ScrollAxes.VERTICAL)
        b.table(NvTables.Visual.KEY, 2, NvTables.Visual.WORDS, NvTables.Visual.DENSE)
            .withDefaults(NvTables.Visual.defaults())
            .set(2, NvTables.Visual.OVERFLOW_Y, NvTables.Values.Overflow.SCROLL)
        b.table(NvTables.Layout.KEY, 3, NvTables.Layout.WORDS, NvTables.Layout.DENSE)
            .withDefaults(NvTables.Layout.defaults())
            .set(4, NvTables.Layout.POSITION, NvTables.Values.Position.STICKY)
            .set(4, NvTables.Layout.INSET_TOP, lengthPoints(0f))
            .set(5, NvTables.Layout.POSITION, NvTables.Values.Position.STICKY)
            .set(6, NvTables.Layout.POSITION, NvTables.Values.Position.STICKY)
            .set(6, NvTables.Layout.INSET_TOP, lengthPoints(20f))
            .set(7, NvTables.Layout.POSITION, NvTables.Values.Position.STICKY)
            .set(7, NvTables.Layout.INSET_TOP, lengthPoints(45f))

        val reader = b.attach(SceneReader())
        val lt = reader.findTable(NvTables.Layout.KEY)
        val vt = reader.findTable(NvTables.Visual.KEY)
        val st = reader.findTable(NvTables.Scroll.KEY)

        val cA = StickyPosition.resolve(reader, lt, vt, st, 4)!!
        assertTrue(StickyPosition.isSticky(reader, lt, 5))
        assertNull("all-auto sticky has null clamp constraint", StickyPosition.resolve(reader, lt, vt, st, 5))
        val cB = StickyPosition.resolve(reader, lt, vt, st, 6)!!
        val cC = StickyPosition.resolve(reader, lt, vt, st, 7)!!
        // B links across all-auto 5 directly to active grandparent 4!
        assertEquals(reader.nodeId(4), cB.parentStickyId)
        assertEquals(1, cB.stickyDepth)
        assertEquals(reader.nodeId(6), cC.parentStickyId)
        assertEquals(2, cC.stickyDepth)

        // 3-level nested chain evaluation + relayout recovery + actual removal reset.
        val vA = FrameLayout(activity).also { host.addView(it); it.layout(0, 0, 300, 180); it.translationY = 7f }
        val vAuto = FrameLayout(activity).also { host.addView(it); it.layout(0, 0, 300, 160) }
        val vB = FrameLayout(activity).also { host.addView(it); it.layout(0, 10, 300, 130) }
        val vC = FrameLayout(activity).also { host.addView(it); it.layout(0, 20, 300, 50) }
        val nA = NvViewNode(reader.nodeId(4), SceneSemantics.Kind.CONTAINER, vA, vA, NvTables.Values.ScrollAxes.NONE).apply { y = 0f }
        val nAuto = NvViewNode(reader.nodeId(5), SceneSemantics.Kind.CONTAINER, vAuto, vAuto, NvTables.Values.ScrollAxes.NONE).apply { y = 0f }
        val nB = NvViewNode(reader.nodeId(6), SceneSemantics.Kind.CONTAINER, vB, vB, NvTables.Values.ScrollAxes.NONE).apply { y = 10f }
        val nC = NvViewNode(reader.nodeId(7), SceneSemantics.Kind.CONTAINER, vC, vC, NvTables.Values.ScrollAxes.NONE).apply { y = 20f }

        val helper = NvStickyOffset()
        val bA = NvStickyOffset.Binding(nA.id, cA).also { helper.addBindingForTest(it) }
        val bAuto = NvStickyOffset.Binding(nAuto.id, null).also { helper.addBindingForTest(it) }
        val bB = NvStickyOffset.Binding(nB.id, cB).also { helper.addBindingForTest(it) }
        val bC = NvStickyOffset.Binding(nC.id, cC).also { helper.addBindingForTest(it) }

        helper.applyBinding(nA, bA, 0f, 200f, 0f, 0f, 1f)
        helper.applyBinding(nAuto, bAuto, 0f, 200f, 0f, 0f, 1f)
        helper.applyBinding(nB, bB, 0f, 200f, bA.cumDxDp, bA.cumDyDp, 1f)
        helper.applyBinding(nC, bC, 0f, 200f, bB.cumDxDp, bB.cumDyDp, 1f)
        assertEquals(200, vA.top)
        assertEquals(7f, vA.translationY, 1e-4f)
        assertEquals("sticky stacking uses child order, never translationZ", 0f, vAuto.translationZ, 1e-4f)
        assertEquals(0f, vA.z, 1e-4f)
        assertEquals(20, vB.top) // base 10 + 10
        assertEquals(35, vC.top) // base 20 + 15

        // A layout puts the view back to its margins, and it stays in view. Removal gives it back its place.
        vA.layout(0, 0, 300, 180)
        assertEquals(200, vA.top)
        vA.layout(0, 0, 300, 190)
        assertEquals("also with another size", 200, vA.top)
        helper.applyBinding(nA, bA, 0f, 150f, 0f, 0f, 1f)
        vA.layout(0, 0, 300, 180)
        assertEquals(150, vA.top)
        helper.remove(nA, 1f)
        vA.layout(0, 0, 300, 170)
        assertEquals(0, vA.top)
        assertEquals(0f, vA.translationZ, 1e-4f)
        helper.remove(nAuto, 1f)
        assertEquals(0f, vAuto.translationZ, 1e-4f)

        // 2D ScrollAxes.BOTH reads horizontal scroll from inner child and vertical from outer view.
        val outer2d = FrameLayout(activity)
        val inner2d = FrameLayout(activity)
        outer2d.addView(inner2d)
        host.addView(outer2d)
        outer2d.layout(0, 0, 300, 200)
        inner2d.layout(0, 0, 300, 600)
        outer2d.scrollTo(0, 120)
        inner2d.scrollTo(80, 0)
        val scNode = NvViewNode(reader.nodeId(2), SceneSemantics.Kind.SCROLL, outer2d, inner2d, NvTables.Values.ScrollAxes.BOTH)
        assertEquals(80f, NvStickyOffset.liveScrollX(scNode, 1f), 1e-4f)
        assertEquals(120f, NvStickyOffset.liveScrollY(scNode, 1f), 1e-4f)
    }

    /** Whatever else asks for a layout, as a heading that is new on its shelf does, must not move what is pinned. */
    @Test
    fun stickyBoxStaysInViewThroughLayoutsOfTheContent() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        val root = FrameLayout(activity)
        val renderer = NvSceneRenderer(activity, root, 1f)
        val b = PackedSceneBuilder(6, 1L, 1)
        b.rect(1, 0f, 0f, 300f, 200f)
        b.node(2, 1, 0f, 0f, 300f, 200f)
        b.node(3, 2, 0f, 0f, 300f, 900f)
        b.node(4, 3, 0f, 0f, 300f, 0f)
        b.node(5, 4, 0f, 0f, 300f, 40f)
        b.table(NvTables.Scroll.KEY, 1, NvTables.Scroll.WORDS, NvTables.Scroll.DENSE)
            .withDefaults(NvTables.Scroll.defaults())
            .set(2, NvTables.Scroll.AXES, NvTables.Values.ScrollAxes.VERTICAL)
        b.table(NvTables.Visual.KEY, 2, NvTables.Visual.WORDS, NvTables.Visual.DENSE)
            .withDefaults(NvTables.Visual.defaults())
            .set(2, NvTables.Visual.OVERFLOW_Y, NvTables.Values.Overflow.SCROLL)
        b.table(NvTables.Layout.KEY, 3, NvTables.Layout.WORDS, NvTables.Layout.DENSE)
            .withDefaults(NvTables.Layout.defaults())
            .set(4, NvTables.Layout.POSITION, NvTables.Values.Position.STICKY)
            .set(4, NvTables.Layout.INSET_TOP, lengthPoints(0f))
        val reader = b.attach(SceneReader())
        renderer.apply(reader, FakeFrameHost())
        val scroller = renderer.viewOf(reader.nodeId(2))
        fun layOut() {
            scroller.measure(
                View.MeasureSpec.makeMeasureSpec(300, View.MeasureSpec.EXACTLY),
                View.MeasureSpec.makeMeasureSpec(200, View.MeasureSpec.EXACTLY),
            )
            scroller.layout(0, 0, 300, 200)
        }
        layOut()
        val shelf = renderer.viewOf(reader.nodeId(4))
        for (y in intArrayOf(120, 60)) {
            scroller.scrollTo(0, y)
            assertEquals(y, shelf.top)
            renderer.viewOf(reader.nodeId(5)).requestLayout()
            layOut()
            assertEquals("a layout does not take it out of view", y, shelf.top)
        }
        scroller.scrollTo(0, 0)
        assertEquals(0, shelf.top)
    }

    @Test
    fun rtlHorizontalScrollerReconcilesOnSingleFirstLayoutAndViewportShrink() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        val root = FrameLayout(activity)
        val renderer = NvSceneRenderer(activity, root, 1f)
        val fakeHost = FakeFrameHost()

        fun buildRtlFrame(frameId: Long, vpW: Float): PackedSceneBuilder {
            val b = PackedSceneBuilder(6, frameId, 1)
            b.rect(1, 0f, 0f, 300f, 100f)
            b.node(2, 1, 0f, 0f, vpW, 100f)
            b.node(3, 2, vpW - 600f, 0f, 600f, 100f)
            b.layoutDirection(2, NvRuntimeAbi.LAYOUT_DIR_RTL)
            b.layoutDirection(3, NvRuntimeAbi.LAYOUT_DIR_RTL)
            b.table(NvTables.Scroll.KEY, 1, NvTables.Scroll.WORDS, NvTables.Scroll.DENSE)
                .withDefaults(NvTables.Scroll.defaults())
                .set(2, NvTables.Scroll.AXES, NvTables.Values.ScrollAxes.HORIZONTAL)
            return b
        }

        // Frame 1: implicit logical 0 on 600px RTL content in 200px viewport -> phys scrollX = 400 on FIRST single layout!
        val r1 = buildRtlFrame(1L, 200f).attach(SceneReader())
        renderer.apply(r1, fakeHost)
        val sv = renderer.viewOf(r1.nodeId(2)) as HorizontalScrollView
        sv.measure(
            View.MeasureSpec.makeMeasureSpec(200, View.MeasureSpec.EXACTLY),
            View.MeasureSpec.makeMeasureSpec(100, View.MeasureSpec.EXACTLY),
        )
        sv.layout(0, 0, 200, 100)
        assertEquals(400, sv.scrollX)

        // Frame 2: viewport shrinks 200 -> 150 on unchanged 600px RTL content -> phys scrollX = 450 on ONE single layout!
        val r2 = buildRtlFrame(2L, 150f).attach(SceneReader())
        renderer.apply(r2, fakeHost)
        sv.measure(
            View.MeasureSpec.makeMeasureSpec(150, View.MeasureSpec.EXACTLY),
            View.MeasureSpec.makeMeasureSpec(100, View.MeasureSpec.EXACTLY),
        )
        sv.layout(0, 0, 150, 100)
        assertEquals(450, sv.scrollX)
    }
}
