package io.github.nativeview.android

import android.view.MotionEvent
import android.widget.HorizontalScrollView
import io.github.nativeview.host.generated.NvAbi
import io.github.nativeview.host.generated.NvTables
import java.util.concurrent.TimeUnit
import org.junit.Assert.assertEquals
import org.junit.Test
import org.robolectric.shadows.ShadowLooper

/** A gesture ends on an item of the scene that is on the screen then, however deep it is. */
class NvScrollSnapTest : RendererTestBase() {
    /** The board of a phone: a canvas, a slot and a remount node are between the scroller (2) and each stage. */
    private fun board(frame: Long, stages: Int, dirty: IntArray? = null): TestScene {
        val s = TestScene(capacity = 24, frameId = frame).node(2, 1, 0f, 0f, 300f, 100f).node(3, 2, 0f, 0f, 1200f, 100f)
        val layout = s.table(NvTables.Layout.KEY, NvTables.Layout.WORDS)
        val scroll = s.table(NvTables.Scroll.KEY, NvTables.Scroll.WORDS)
        s.set(scroll, 2, NvTables.Scroll.AXES, NvTables.Values.ScrollAxes.HORIZONTAL)
        s.set(scroll, 2, NvTables.Scroll.SCROLL_SNAP_AXIS, NvTables.Values.ScrollSnapAxis.X)
        s.set(scroll, 2, NvTables.Scroll.SCROLL_SNAP_STRICTNESS, NvTables.Values.ScrollSnapStrictness.MANDATORY)
        s.setEvents(scroll, 2, NvTables.Scroll.EVENTS_WORD, NvTables.Values.ScrollEventSet.SNAP)
        for (stage in 0 until stages) {
            val slot = 4 + stage * 3
            for (node in slot..slot + 2) s.node(node, if (node == slot) 3 else node - 1, stage * 300f, 0f, 300f, 100f)
            s.set(layout, slot + 2, NvTables.Layout.SCROLL_SNAP_ALIGN, NvTables.Values.ScrollSnapAlign.START)
            s.set(layout, slot + 2, NvTables.Layout.SCROLL_SNAP_STOP, NvTables.Values.ScrollSnapStop.ALWAYS)
        }
        if (dirty != null) s.dirty = dirty
        return s
    }

    /** Shows [s] and returns its scroller, laid out. */
    private fun show(s: TestScene): HorizontalScrollView {
        host.scene = s
        apply(s)
        return (view(s, 2) as HorizontalScrollView).also { layout(it, 300, 100) }
    }

    private fun swipe(view: HorizontalScrollView, releasedAt: Int, velocity: Int) {
        fun touch(action: Int) = MotionEvent.obtain(0L, 0L, action, 150f, 50f, 0).let { view.onTouchEvent(it); it.recycle() }
        touch(MotionEvent.ACTION_DOWN)
        view.scrollTo(releasedAt, 0)
        touch(MotionEvent.ACTION_UP)
        // A scroll view does this while it takes the finger up.
        if (velocity != 0) view.fling(velocity)
        ShadowLooper.idleMainLooper(1L, TimeUnit.SECONDS)
        repeat(60) { view.computeScroll(); ShadowLooper.idleMainLooper(16L, TimeUnit.MILLISECONDS) }
    }

    /** Offset and item of the last `ScrollEvent::Snap`. */
    private fun rest(): Pair<Float, Int> = host.rings
        .last { it.isEvent(NvAbi.TABLE_SCROLL, NvAbi.SCROLL_EVENT_SNAP) }
        .let { it.payloadF32(0, 0) to it.payloadU32(0, 4) - 1 }

    @Test
    fun aFastFlingGoesToTheNextStageAndNotFurther() {
        val view = show(board(1L, stages = 4))
        swipe(view, releasedAt = 40, velocity = 20_000)
        assertEquals(300, view.scrollX)
        assertEquals(300f to 1, rest())
        swipe(view, releasedAt = 340, velocity = 20_000)
        assertEquals(600f to 2, rest())
        swipe(view, releasedAt = 560, velocity = -20_000)
        assertEquals(300f to 1, rest())
    }

    /** The runtime answers every step with a frame that has its own offset, and does not hold up the view with that. */
    @Test
    fun aFlingGoesToTheNextStageWhileTheRuntimeAnswers() {
        val s = board(1L, stages = 4)
        val view = show(s)
        var frame = 1L
        host.answer = {
            if (it.isEvent(NvAbi.TABLE_SCROLL, NvAbi.SCROLL_EVENT_SCROLL)) {
                val (x, y) = host.offsets.getValue(s.id(2))
                apply(board(++frame, stages = 4, dirty = intArrayOf()).scroll(2, x, y))
            }
        }
        swipe(view, releasedAt = 155, velocity = 2_000)
        assertEquals(300f to 1, rest())
        assertEquals(300f to 0f, host.offsets[s.id(2)])
        swipe(view, releasedAt = 180, velocity = -2_000)
        assertEquals(0f to 0, rest())
    }

    @Test
    fun aSlowDragGoesToTheNearestStage() {
        val view = show(board(1L, stages = 4))
        swipe(view, releasedAt = 140, velocity = 0)
        assertEquals(0f to 0, rest())
        swipe(view, releasedAt = 160, velocity = 0)
        assertEquals(300f to 1, rest())
    }

    /** A list mounts the stages near the port, and does not touch the scroller when it does. */
    @Test
    fun aStageThatMountedAfterTheScrollerIsAnItemToo() {
        show(board(1L, stages = 1))
        val view = show(board(2L, stages = 4, dirty = (7..15).toList().toIntArray()))
        swipe(view, releasedAt = 40, velocity = 20_000)
        assertEquals(300f to 1, rest())
    }
}
