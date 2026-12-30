package io.github.nativeview.compose

import androidx.compose.foundation.layout.size
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.test.TouchInjectionScope
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.swipeLeft
import androidx.compose.ui.test.swipeRight
import androidx.compose.ui.unit.dp
import io.github.nativeview.host.generated.NvAbi
import io.github.nativeview.host.generated.NvTables
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/** A gesture ends on an item of the scene that is on the screen then, however deep it is. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class NvScrollSnapComposeTest {
    @get:Rule
    val compose = createComposeRule()

    /** The board of a phone: a canvas, a slot and a remount node are between the scroller (2) and each stage. */
    private val board = TestScene(capacity = 24).node(2, 1, 0f, 0f, 300f, 100f).node(3, 2, 0f, 0f, 1200f, 100f)
    private val layout = board.table(NvTables.Layout.KEY, NvTables.Layout.WORDS)
    private val scroll = board.table(NvTables.Scroll.KEY, NvTables.Scroll.WORDS)
    private val host = FakeRuntimeHost(board)
    private val controller = NvSurfaceController(host)

    init {
        board.set(scroll, 2, NvTables.Scroll.AXES, NvTables.Values.ScrollAxes.HORIZONTAL)
        board.set(scroll, 2, NvTables.Scroll.SCROLL_SNAP_AXIS, NvTables.Values.ScrollSnapAxis.X)
        board.set(scroll, 2, NvTables.Scroll.SCROLL_SNAP_STRICTNESS, NvTables.Values.ScrollSnapStrictness.MANDATORY)
        board.setEvents(scroll, 2, NvTables.Scroll.EVENTS_WORD, NvTables.Values.ScrollEventSet.SNAP)
    }

    /** Mounts [stages], and says nothing of the scroller, as a virtual list does. */
    private fun mount(stages: IntRange) {
        for (stage in stages) {
            val slot = 4 + stage * 3
            for (node in slot..slot + 2) board.node(node, if (node == slot) 3 else node - 1, stage * 300f, 0f, 300f, 100f)
            board.set(layout, slot + 2, NvTables.Layout.SCROLL_SNAP_ALIGN, NvTables.Values.ScrollSnapAlign.START)
            board.set(layout, slot + 2, NvTables.Layout.SCROLL_SNAP_STOP, NvTables.Values.ScrollSnapStop.ALWAYS)
        }
        board.dirty = stages.flatMap { 4 + it * 3..6 + it * 3 }.toIntArray()
    }

    private fun show() {
        controller.start(NvSource.App("/libnv_app.so"))
        compose.setContent { NvSurface(controller, Modifier.size(300.dp, 100.dp)) }
        compose.waitForIdle()
    }

    private fun gesture(block: TouchInjectionScope.() -> Unit) {
        compose.onRoot().performTouchInput(block)
        compose.waitForIdle()
    }

    /** Offset and item of the last `ScrollEvent::Snap`. */
    private fun rest(): Pair<Float, Int> = host.rings
        .last { it.isEvent(NvAbi.TABLE_SCROLL, NvAbi.SCROLL_EVENT_SNAP) }
        .let { it.payloadF32(0, 0) to it.payloadU32(0, 4) - 1 }

    @Test
    fun aFastFlingGoesToTheNextStageAndNotFurther() {
        mount(0..3)
        board.dirty = null
        show()
        gesture { swipeLeft(startX = 280f, endX = 100f, durationMillis = 40L) }
        assertEquals(300f to 1, rest())
        gesture { swipeLeft(startX = 280f, endX = 100f, durationMillis = 40L) }
        assertEquals(600f to 2, rest())
        gesture { swipeRight(startX = 100f, endX = 280f, durationMillis = 40L) }
        assertEquals(300f to 1, rest())
    }

    /** `Always` counts from where the last fling went, not from where the first of the two swipes began. */
    @Test
    fun aSecondSwipeBeforeTheFirstOneRestsGoesOneStageFurther() {
        mount(0..3)
        board.dirty = null
        show()
        compose.mainClock.autoAdvance = false
        try {
            compose.onRoot().performTouchInput { swipeLeft(startX = 280f, endX = 60f, durationMillis = 40L) }
            // On its way to the first stage, and past the slop of the next touch.
            repeat(12) { compose.mainClock.advanceTimeByFrame() }
            compose.onRoot().performTouchInput { swipeLeft(startX = 280f, endX = 60f, durationMillis = 40L) }
        } finally {
            compose.mainClock.autoAdvance = true
        }
        compose.waitForIdle()
        assertEquals(600f to 2, rest())
    }

    @Test
    fun aSlowDragGoesToTheNearestStage() {
        mount(0..3)
        board.dirty = null
        show()
        fun drag(by: Float) = gesture {
            down(Offset(if (by < 0f) 290f else 10f, 50f))
            repeat(10) { moveBy(Offset(by / 10f, 0f), delayMillis = 100L) }
            advanceEventTime(500L)
            up()
        }
        drag(-100f)
        assertEquals(0f to 0, rest())
        drag(-240f)
        assertEquals(300f to 1, rest())
    }

    @Test
    fun aStageThatMountedAfterTheScrollerIsAnItemToo() {
        mount(0..0)
        board.dirty = null
        show()
        mount(1..3)
        compose.runOnIdle { controller.render() }
        compose.waitForIdle()
        gesture { swipeLeft(startX = 280f, endX = 100f, durationMillis = 40L) }
        assertEquals(300f to 1, rest())
    }
}
