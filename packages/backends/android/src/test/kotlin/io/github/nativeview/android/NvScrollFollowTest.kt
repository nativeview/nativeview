package io.github.nativeview.android

import android.os.SystemClock
import android.view.MotionEvent
import android.view.View
import android.widget.HorizontalScrollView
import android.widget.ScrollView
import io.github.nativeview.host.generated.NvTables
import java.util.concurrent.TimeUnit
import kotlin.math.abs
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.robolectric.shadows.ShadowLooper

/** People scroll a container, and the runtime moves it meanwhile. */
class NvScrollFollowTest : RendererTestBase() {
    private val vertical = NvTables.Values.ScrollAxes.VERTICAL
    private val horizontal = NvTables.Values.ScrollAxes.HORIZONTAL
    private var frame = 0L
    /** The length of the content and the request in the last frame. */
    private var last: Pair<Float, Int>? = null

    /** A list of [length] in a room of 200 × 200 that the runtime has at [offset], or that is at its start and says nothing. */
    private fun show(axes: Int, offset: Float?, length: Float = 9_000f, request: Int = 0): TestScene {
        val s = TestScene(capacity = 6, frameId = ++frame).node(2, 1, 0f, 0f, 200f, 200f)
        if (axes == vertical) s.node(3, 2, 0f, 0f, 200f, length) else s.node(3, 2, 0f, 0f, length, 200f)
        val scroll = s.table(NvTables.Scroll.KEY, NvTables.Scroll.WORDS)
        s.set(scroll, 2, NvTables.Scroll.AXES, axes).set(scroll, 2, NvTables.Scroll.REQUESTED_SCROLL_SEQ, request)
        if (offset != null) if (axes == vertical) s.scroll(2, 0f, offset) else s.scroll(2, offset, 0f)
        // As from the runtime: a new offset alone changes neither the container nor what is in it.
        s.dirty = intArrayOf(2, 3).filter { if (it == 2) last?.second != request else last?.first != length }.toIntArray()
        last = length to request
        apply(s)
        layout(view(s, 2), 200, 200)
        return s
    }

    /** A new list, which people have scrolled to [start]. */
    private fun list(axes: Int, start: Int = 0): View {
        renderer.clear()
        last = null
        val view = view(show(axes, null), 2)
        if (start > 0) scrollTo(view, start)
        ShadowLooper.idleMainLooper(1, TimeUnit.SECONDS)
        host.offsets.clear()
        host.rings.clear()
        host.contentEnd = Float.MAX_VALUE
        return view
    }

    private fun scrollTo(view: View, at: Int) = if (view is ScrollView) view.scrollTo(0, at) else view.scrollTo(at, 0)

    private fun fling(view: View, velocity: Int) = if (view is ScrollView) view.fling(velocity) else (view as HorizontalScrollView).fling(velocity)

    private fun at(view: View): Int = view.scrollX + view.scrollY

    private fun step(view: View) {
        view.computeScroll()
        ShadowLooper.idleMainLooper(16L, TimeUnit.MILLISECONDS)
    }

    private fun stepUntil(view: View, what: String, isDone: () -> Boolean) {
        repeat(400) {
            if (isDone()) return
            step(view)
        }
        throw AssertionError("$what: not in 400 steps, at ${at(view)}")
    }

    /** Lets it all come to an end. Android takes a list for still after 60 ms without a step. */
    private fun rest(view: View): Int {
        var last = at(view)
        var still = 0
        stepUntil(view, "it never rests") {
            still = if (at(view) == last) still + 1 else 0
            last = at(view)
            still > 10
        }
        return last
    }

    /** Every place that the app was told, along the axis that scrolls. */
    private fun told(): List<Float> = host.scrolls().map { (x, y) -> x + y }

    private fun assertTheRuntimeIsAt(what: String, view: View) {
        val (x, y) = host.offsets.values.lastOrNull() ?: return
        assertEquals(what, at(view).toFloat(), x + y)
    }

    /** The focus is scrolled into sight, the content gets shorter, or it all starts again: the view shows where the runtime is. */
    @Test
    fun aPlaceThatTheRuntimeChoosesIsShownDuringAFlingAndAfterIt() {
        for (axes in listOf(vertical, horizontal)) for (isOver in listOf(false, true)) {
            for ((name, offset, length) in listOf(
                Triple("the focus", 60f, 9_000f), Triple("shorter content", 40f, 240f), Triple("the start", null, 9_000f),
            )) {
                val what = "$name, axes $axes, after the fling: $isOver"
                val view = list(axes)
                fling(view, 3_000)
                stepUntil(view, what) { at(view) >= 100 }
                // Android still counts a while as scrolling after the last step.
                var before = -1
                if (isOver) stepUntil(view, what) { (at(view) == before).also { before = at(view) } }
                // The frame that the last step has caused.
                show(axes, at(view).toFloat())
                show(axes, offset, length)
                assertEquals(what, offset?.toInt() ?: 0, at(view))
                host.offsets.clear()
                val end = rest(view)
                if (isOver) assertEquals("$what: nobody scrolls it on", offset?.toInt() ?: 0, end)
                assertTheRuntimeIsAt(what, view)
            }
        }
    }

    /** Rows above the ones that people see turn out to be larger. The list moves by as much, and people see it go on. */
    @Test
    fun aFlingGoesOnFromWhereTheRuntimeMovesIt() {
        for (axes in listOf(vertical, horizontal)) for ((start, velocity) in listOf(0 to 4_000, 6_000 to -4_000)) {
            val alone = list(axes, start).also { fling(it, velocity) }.let(::rest)
            assertTrue("$alone", abs(alone - start) > 800)
            val view = list(axes, start)
            fling(view, velocity)
            stepUntil(view, "from $start") { abs(at(view) - start) >= 150 }
            val shift = 300
            val moved = at(view) + shift
            host.rings.clear()
            show(axes, moved.toFloat())
            assertEquals("it is there at once", moved, at(view))
            val end = rest(view)
            val what = "axes $axes from $start: $end, and $alone without the change"
            assertEquals(what, (alone + shift).toFloat(), end.toFloat(), abs(alone - start) * 0.05f)
            val steps = listOf(moved.toFloat()) + told()
            assertTrue("$what: it never goes back: $steps", steps.zipWithNext().all { (a, b) -> if (velocity > 0) b > a else b < a })
            assertTheRuntimeIsAt(what, view)
        }
    }

    /** The view knows of more content than the runtime. A frame that repeats that answer does not hold people up. */
    @Test
    fun aFrameThatRepeatsTheAnswerOfTheRuntimeDoesNotHoldPeopleUp() {
        for (axes in listOf(vertical, horizontal)) {
            val alone = list(axes).also { fling(it, 4_000) }.let(::rest)
            val view = list(axes)
            host.contentEnd = 120f
            fling(view, 4_000)
            var last = 0
            repeat(20) {
                step(view)
                val before = at(view)
                show(axes, minOf(before.toFloat(), 120f))
                assertEquals("axes $axes", before, at(view))
                assertTrue("axes $axes: $before after $last", before >= last)
                last = before
            }
            assertTrue("axes $axes: $last", last > 300)
            assertEquals("axes $axes", alone, rest(view))
            show(axes, 120f)
            assertEquals("axes $axes: nobody scrolls any more", 120, at(view))
        }
    }

    /** People tap the tab of a list that still moves. It goes to its start and stays there. */
    @Test
    fun aRequestOfTheAppEndsAFling() {
        for (axes in listOf(vertical, horizontal)) for (target in listOf(null, 70f, 5_000f)) {
            val view = list(axes)
            fling(view, 4_000)
            stepUntil(view, "axes $axes") { at(view) >= 150 }
            show(axes, at(view).toFloat())
            host.rings.clear()
            show(axes, target, request = 1)
            val end = target?.toInt() ?: 0
            assertEquals("axes $axes", end, at(view))
            assertEquals("axes $axes", end, rest(view))
            assertEquals("the app knows", emptyList<Float>(), told())
        }
    }

    /** The finger is still on the list. It moves the list on from where the runtime has it now. */
    @Test
    fun aFingerMovesOnFromWhereTheRuntimeIs() {
        val view = list(vertical)
        val down = SystemClock.uptimeMillis()
        fun touch(action: Int, y: Float) {
            val event = MotionEvent.obtain(down, SystemClock.uptimeMillis(), action, 100f, y, 0)
            view.dispatchTouchEvent(event)
            event.recycle()
            ShadowLooper.idleMainLooper(16L, TimeUnit.MILLISECONDS)
        }
        touch(MotionEvent.ACTION_DOWN, 190f)
        for (y in listOf(150f, 110f)) touch(MotionEvent.ACTION_MOVE, y)
        val before = at(view)
        assertTrue("$before", before > 30)
        show(vertical, before.toFloat())
        for (place in listOf(20f, 700f)) {
            show(vertical, place)
            assertEquals(place.toInt(), at(view))
            touch(MotionEvent.ACTION_MOVE, if (place == 20f) 100f else 90f)
            assertEquals(place.toInt() + 10, at(view))
            assertTheRuntimeIsAt("at $place", view)
        }
        touch(MotionEvent.ACTION_CANCEL, 90f)
    }

    /** A fling of Android gives the focus to whatever it ends at, and then the scroller around shows that from its start. */
    @Test
    fun aFlingMovesNeitherTheFocusNorTheOtherAxis() {
        renderer.clear()
        val s = TestScene(capacity = 6, frameId = ++frame).node(2, 1, 0f, 0f, 200f, 200f)
            .node(3, 2, 0f, 0f, 4_000f, 400f).node(4, 3, 0f, 0f, 4_000f, 40f).node(5, 3, 3_900f, 300f, 50f, 50f)
        s.set(s.table(NvTables.Scroll.KEY, NvTables.Scroll.WORDS), 2, NvTables.Scroll.AXES, NvTables.Values.ScrollAxes.BOTH)
        apply(s)
        val outer = view(s, 2) as ScrollView
        layout(outer, 200, 200)
        val inner = outer.getChildAt(0) as HorizontalScrollView
        val (wide, held) = listOf(4, 5).map { view(s, it) }
        for (it in listOf(held, wide, inner)) it.isFocusableInTouchMode = true
        for (velocity in intArrayOf(2_000, -2_000)) {
            assertTrue("people and the app can give it the focus", held.requestFocus())
            outer.scrollTo(0, 150)
            inner.scrollTo(1_000, 0)
            inner.fling(velocity)
            repeat(20) { step(inner) }
            assertTrue("$velocity: it goes on", abs(inner.scrollX - 1_000) > 50)
            assertEquals("$velocity: the focus stays", held, outer.findFocus())
            assertEquals("$velocity: the rows stay", 150, outer.scrollY)
            assertTrue(inner.requestFocus() && wide.requestFocus())
        }
    }
}
