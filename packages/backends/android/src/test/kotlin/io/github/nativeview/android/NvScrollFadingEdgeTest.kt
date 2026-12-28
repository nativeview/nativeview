package io.github.nativeview.android

import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.PorterDuff
import android.graphics.PorterDuffXfermode
import android.graphics.RectF
import android.view.View
import android.widget.HorizontalScrollView
import android.widget.ScrollView
import io.github.nativeview.host.generated.NvRuntimeAbi
import io.github.nativeview.host.generated.NvTables
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * Verifies Android Views `Scroll.SCROLLBARS` (`Never`/`Always`/`Auto`), 1D vertical & horizontal
 * fading edges, `ScrollAxes.BOTH` keeping BOTH scrollbars strictly outside the fading-edge mask
 * with zero steady-state allocations, and RTL horizontal fading-edge extents.
 */
class NvScrollFadingEdgeTest : RendererTestBase() {
    private class RecordingCanvas : Canvas(Bitmap.createBitmap(600, 600, Bitmap.Config.ARGB_8888)) {
        val events = mutableListOf<String>()
        val dstInRects = mutableListOf<RectF>()
        val dstInPaints = mutableListOf<Paint>()
        val dstInShaders = mutableListOf<Any?>()
        var saveLayerCalls = 0
        private val layerCounts = ArrayDeque<Int>()

        override fun saveLayer(left: Float, top: Float, right: Float, bottom: Float, paint: Paint?): Int {
            saveLayerCalls++
            val sc = super.saveLayer(left, top, right, bottom, paint)
            layerCounts.addLast(sc)
            events.add("saveLayer")
            return sc
        }

        override fun restoreToCount(saveCount: Int) {
            while (layerCounts.isNotEmpty() && saveCount <= layerCounts.last()) {
                layerCounts.removeLast()
                events.add("restore")
            }
            super.restoreToCount(saveCount)
        }

        override fun drawRect(left: Float, top: Float, right: Float, bottom: Float, paint: Paint) {
            if (paint.xfermode is PorterDuffXfermode) {
                dstInRects.add(RectF(left, top, right, bottom))
                dstInPaints.add(paint)
                dstInShaders.add(paint.shader)
                events.add("fadeRect")
            }
            super.drawRect(left, top, right, bottom, paint)
        }
    }

    @Test
    fun scrollbarsPolicyWiresNeverAlwaysAndAutoAcrossAllAxes() {
        fun applyPolicy(frame: Long, axes: Int, policy: Int): View {
            val s = TestScene(capacity = 8, frameId = frame)
                .node(2, 1, 0f, 0f, 200f, 120f)
                .node(3, 2, 0f, 0f, 600f, 600f)
            val sc = s.table(NvTables.Scroll.KEY, NvTables.Scroll.WORDS)
            s.set(sc, 2, NvTables.Scroll.AXES, axes)
            s.set(sc, 2, NvTables.Scroll.SCROLLBARS, policy)
            apply(s)
            return view(s, 2)
        }

        // Vertical: Never -> Always -> Auto
        val vNever = applyPolicy(1L, NvTables.Values.ScrollAxes.VERTICAL, NvTables.Values.Scrollbars.NEVER)
        assertFalse(vNever.isVerticalScrollBarEnabled)
        assertFalse(vNever.isHorizontalScrollBarEnabled)

        val vAlways = applyPolicy(2L, NvTables.Values.ScrollAxes.VERTICAL, NvTables.Values.Scrollbars.ALWAYS)
        assertTrue(vAlways.isVerticalScrollBarEnabled)
        assertFalse(vAlways.isScrollbarFadingEnabled)

        val vAuto = applyPolicy(3L, NvTables.Values.ScrollAxes.VERTICAL, NvTables.Values.Scrollbars.AUTO)
        assertTrue(vAuto.isVerticalScrollBarEnabled)
        assertTrue(vAuto.isScrollbarFadingEnabled)

        // Horizontal: Never -> Always -> Auto
        val hNever = applyPolicy(4L, NvTables.Values.ScrollAxes.HORIZONTAL, NvTables.Values.Scrollbars.NEVER)
        assertFalse(hNever.isHorizontalScrollBarEnabled)
        assertFalse(hNever.isVerticalScrollBarEnabled)

        val hAlways = applyPolicy(5L, NvTables.Values.ScrollAxes.HORIZONTAL, NvTables.Values.Scrollbars.ALWAYS)
        assertTrue(hAlways.isHorizontalScrollBarEnabled)
        assertFalse(hAlways.isScrollbarFadingEnabled)

        val hAuto = applyPolicy(6L, NvTables.Values.ScrollAxes.HORIZONTAL, NvTables.Values.Scrollbars.AUTO)
        assertTrue(hAuto.isHorizontalScrollBarEnabled)
        assertTrue(hAuto.isScrollbarFadingEnabled)

        // Both: outer vertical + inner horizontal follow Never / Always / Auto in lockstep.
        val bNever = applyPolicy(7L, NvTables.Values.ScrollAxes.BOTH, NvTables.Values.Scrollbars.NEVER) as ScrollView
        val bNeverInner = bNever.getChildAt(0) as HorizontalScrollView
        assertFalse(bNever.isVerticalScrollBarEnabled)
        assertFalse(bNeverInner.isHorizontalScrollBarEnabled)

        val bAlways = applyPolicy(8L, NvTables.Values.ScrollAxes.BOTH, NvTables.Values.Scrollbars.ALWAYS) as ScrollView
        val bAlwaysInner = bAlways.getChildAt(0) as HorizontalScrollView
        assertTrue(bAlways.isVerticalScrollBarEnabled)
        assertFalse(bAlways.isScrollbarFadingEnabled)
        assertTrue(bAlwaysInner.isHorizontalScrollBarEnabled)
        assertFalse(bAlwaysInner.isScrollbarFadingEnabled)

        val bAuto = applyPolicy(9L, NvTables.Values.ScrollAxes.BOTH, NvTables.Values.Scrollbars.AUTO) as ScrollView
        val bAutoInner = bAuto.getChildAt(0) as HorizontalScrollView
        assertTrue(bAuto.isVerticalScrollBarEnabled)
        assertTrue(bAuto.isScrollbarFadingEnabled)
        assertTrue(bAutoInner.isHorizontalScrollBarEnabled)
        assertTrue(bAutoInner.isScrollbarFadingEnabled)
    }

    @Test
    fun oneAxisFadingEdgesUseNativeFadingAndDisableCleanly() {
        renderer.setDensity(2f)
        val s1 = TestScene(capacity = 8, frameId = 1L)
            .node(2, 1, 0f, 0f, 200f, 120f)
            .node(3, 2, 0f, 0f, 200f, 500f)
        val sc1 = s1.table(NvTables.Scroll.KEY, NvTables.Scroll.WORDS)
        s1.set(sc1, 2, NvTables.Scroll.AXES, NvTables.Values.ScrollAxes.VERTICAL)
        s1.set(sc1, 2, NvTables.Scroll.FADING_EDGE_LENGTH, 24f)
        apply(s1)

        val sv = view(s1, 2) as ScrollView
        assertTrue(sv.isVerticalFadingEdgeEnabled)
        assertEquals(48, sv.verticalFadingEdgeLength)

        val s2 = TestScene(capacity = 8, frameId = 2L)
            .node(2, 1, 0f, 0f, 200f, 120f)
            .node(3, 2, 0f, 0f, 200f, 500f)
        val sc2 = s2.table(NvTables.Scroll.KEY, NvTables.Scroll.WORDS)
        s2.set(sc2, 2, NvTables.Scroll.AXES, NvTables.Values.ScrollAxes.VERTICAL)
        s2.set(sc2, 2, NvTables.Scroll.FADING_EDGE_LENGTH, 0f)
        s2.dirty = intArrayOf(2)
        apply(s2)
        assertFalse(sv.isVerticalFadingEdgeEnabled)
        assertEquals(0, sv.verticalFadingEdgeLength)

        val s3 = TestScene(capacity = 8, frameId = 3L)
            .node(4, 1, 0f, 0f, 200f, 120f)
            .node(5, 4, 0f, 0f, 600f, 120f)
        val sc3 = s3.table(NvTables.Scroll.KEY, NvTables.Scroll.WORDS)
        s3.set(sc3, 4, NvTables.Scroll.AXES, NvTables.Values.ScrollAxes.HORIZONTAL)
        s3.set(sc3, 4, NvTables.Scroll.FADING_EDGE_LENGTH, 18f)
        apply(s3)
        val hsv = view(s3, 4) as HorizontalScrollView
        assertTrue(hsv.isHorizontalFadingEdgeEnabled)
        assertEquals(36, hsv.horizontalFadingEdgeLength)
    }

    @Test
    fun bothAxesFadeMasksContentOnlyKeepingScrollbarsOutsideAndReusesPaintObjects() {
        val s1 = TestScene(capacity = 8, frameId = 1L)
            .node(2, 1, 0f, 0f, 200f, 120f)
            .node(3, 2, 0f, 0f, 600f, 500f)
        val sc = s1.table(NvTables.Scroll.KEY, NvTables.Scroll.WORDS)
        s1.set(sc, 2, NvTables.Scroll.AXES, NvTables.Values.ScrollAxes.BOTH)
        s1.set(sc, 2, NvTables.Scroll.SCROLLBARS, NvTables.Values.Scrollbars.ALWAYS)
        s1.set(sc, 2, NvTables.Scroll.FADING_EDGE_LENGTH, 30f)
        apply(s1)

        val outer = view(s1, 2) as ScrollView
        layout(outer, 200, 120)
        val inner = outer.getChildAt(0) as HorizontalScrollView

        // Outer native vertical fade MUST stay disabled so it never masks inner's horizontal scrollbar,
        // and inner native horizontal fade is unified into inner.dispatchDraw before onDrawForeground.
        assertFalse("outer native vertical fade must be off in BOTH mode", outer.isVerticalFadingEdgeEnabled)
        assertFalse("inner native horizontal fade must be off in BOTH mode", inner.isHorizontalFadingEdgeEnabled)
        assertTrue(outer.isVerticalScrollBarEnabled)
        assertTrue(inner.isHorizontalScrollBarEnabled)

        // At scroll (0, 0): only bottom (y=90..120) and right (x=170..200) edges fade inside one saveLayer.
        val c0 = RecordingCanvas()
        outer.draw(c0)
        assertEquals("one saveLayer for active both-axis fade", 1, c0.saveLayerCalls)
        assertEquals("at (0,0) only bottom and right edges fade", 2, c0.dstInRects.size)
        assertEquals(RectF(0f, 90f, 200f, 120f), c0.dstInRects[0])
        assertEquals(RectF(170f, 0f, 200f, 120f), c0.dstInRects[1])
        assertEquals("fade layer restores before scrollbars paint", "restore", c0.events.last())

        val firstPaint = c0.dstInPaints.first()
        val firstShader = c0.dstInShaders.first()
        assertNotNull(firstPaint)
        assertNotNull(firstShader)

        // Mid-scroll (100, 150): all 4 edges fade in viewport coordinates [100..300] x [150..270]
        // and reuse the exact same Paint and LinearGradient instances (zero steady-state allocations).
        outer.scrollTo(0, 150)
        inner.scrollTo(100, 0)
        val cMid = RecordingCanvas()
        outer.draw(cMid)
        assertEquals(1, cMid.saveLayerCalls)
        assertEquals("mid-scroll activates all 4 edges", 4, cMid.dstInRects.size)
        assertEquals(RectF(100f, 150f, 300f, 180f), cMid.dstInRects[0]) // top
        assertEquals(RectF(100f, 240f, 300f, 270f), cMid.dstInRects[1]) // bottom
        assertEquals(RectF(100f, 150f, 130f, 270f), cMid.dstInRects[2]) // left
        assertEquals(RectF(270f, 150f, 300f, 270f), cMid.dstInRects[3]) // right
        assertSame("Paint must be reused across scroll frames", firstPaint, cMid.dstInPaints.first())
        assertSame("LinearGradient must be reused across scroll frames", firstShader, cMid.dstInShaders.first())

        // Non-overflowing content: zero saveLayer calls.
        val sFlat = TestScene(capacity = 8, frameId = 2L)
            .node(2, 1, 0f, 0f, 200f, 120f)
            .node(3, 2, 0f, 0f, 150f, 100f)
        val scFlat = sFlat.table(NvTables.Scroll.KEY, NvTables.Scroll.WORDS)
        sFlat.set(scFlat, 2, NvTables.Scroll.AXES, NvTables.Values.ScrollAxes.BOTH)
        sFlat.set(scFlat, 2, NvTables.Scroll.FADING_EDGE_LENGTH, 30f)
        sFlat.dirty = intArrayOf(2, 3)
        apply(sFlat)
        layout(outer, 200, 120)
        val cFlat = RecordingCanvas()
        outer.draw(cFlat)
        assertEquals("non-overflowing BOTH scroll skips saveLayer", 0, cFlat.saveLayerCalls)
    }

    @Test
    fun rtlHorizontalFadingEdgesFadeLeftAtStartAndRightAtEnd() {
        val s1 = TestScene(capacity = 8, frameId = 1L)
            .node(2, 1, 0f, 0f, 200f, 100f)
            .node(3, 2, -400f, 0f, 600f, 100f)
            .layoutDirection(2, NvRuntimeAbi.LAYOUT_DIR_RTL)
        val sc = s1.table(NvTables.Scroll.KEY, NvTables.Scroll.WORDS)
        s1.set(sc, 2, NvTables.Scroll.AXES, NvTables.Values.ScrollAxes.BOTH)
        s1.set(sc, 2, NvTables.Scroll.FADING_EDGE_LENGTH, 30f)
        apply(s1)

        val outer = view(s1, 2) as ScrollView
        layout(outer, 200, 100)
        val inner = outer.getChildAt(0) as HorizontalScrollView

        // RTL core scroll_x = 0 maps to physical right start (native scrollX = maxX = 400):
        // left edge [400..430] fades; right edge does NOT fade.
        assertEquals(400, inner.scrollX)
        val cStart = RecordingCanvas()
        outer.draw(cStart)
        assertEquals(1, cStart.dstInRects.size)
        assertEquals(RectF(400f, 0f, 430f, 100f), cStart.dstInRects[0])

        // RTL core scroll_x = -400 maps to physical left end (native scrollX = 0):
        // right edge [170..200] fades; left edge does NOT fade.
        inner.scrollTo(0, 0)
        val cEnd = RecordingCanvas()
        outer.draw(cEnd)
        assertEquals(1, cEnd.dstInRects.size)
        assertEquals(RectF(170f, 0f, 200f, 100f), cEnd.dstInRects[0])
    }

    @Test
    fun bothAxisOuterHeightResizeInvalidatesInnerAndUpdatesBottomFadeGeometry() {
        val s1 = TestScene(capacity = 8, frameId = 1L)
            .node(2, 1, 0f, 0f, 200f, 120f)
            .node(3, 2, 0f, 0f, 600f, 400f)
        val sc = s1.table(NvTables.Scroll.KEY, NvTables.Scroll.WORDS)
        s1.set(sc, 2, NvTables.Scroll.AXES, NvTables.Values.ScrollAxes.BOTH)
        s1.set(sc, 2, NvTables.Scroll.FADING_EDGE_LENGTH, 30f)
        apply(s1)

        val outer = view(s1, 2) as ScrollView
        layout(outer, 200, 120)
        val inner = outer.getChildAt(0) as HorizontalScrollView
        val innerShadow = org.robolectric.Shadows.shadowOf(inner)

        // Initial viewport height 120 at scrollY=0: bottom fade sits at [90..120].
        val c0 = RecordingCanvas()
        outer.draw(c0)
        assertEquals(listOf(RectF(0f, 90f, 200f, 120f), RectF(170f, 0f, 200f, 120f)), c0.dstInRects)

        // Grow outer height 120 -> 200 without changing scrollY: onSizeChanged must invalidate
        // inner and move the bottom fade to [170..200].
        innerShadow.clearWasInvalidated()
        assertEquals(0, outer.scrollY)
        layout(outer, 200, 200)
        assertTrue("outer height resize must invalidate inner horizontal scroller", innerShadow.wasInvalidated())
        val cResized = RecordingCanvas()
        outer.draw(cResized)
        assertEquals(listOf(RectF(0f, 170f, 200f, 200f), RectF(170f, 0f, 200f, 200f)), cResized.dstInRects)

        // Grow outer height to 400 (matches content height, zero vertical overflow): bottom fade vanishes.
        innerShadow.clearWasInvalidated()
        layout(outer, 200, 400)
        assertTrue(innerShadow.wasInvalidated())
        val cNoVertOverflow = RecordingCanvas()
        outer.draw(cNoVertOverflow)
        assertEquals(listOf(RectF(170f, 0f, 200f, 400f)), cNoVertOverflow.dstInRects)
    }
}
