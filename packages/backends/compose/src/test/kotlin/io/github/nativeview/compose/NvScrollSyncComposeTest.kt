package io.github.nativeview.compose

import androidx.compose.foundation.layout.size
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.swipeDown
import androidx.compose.ui.test.swipeUp
import androidx.compose.ui.unit.dp
import io.github.nativeview.host.EventRingReader
import io.github.nativeview.host.FrameHost
import io.github.nativeview.host.generated.NvAbi
import io.github.nativeview.host.generated.NvTables
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/** Synchronous `NestedScrollConnection` scroll dispatch, `ScrollEvent::Prepare` on fling, and containment tests. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class NvScrollSyncComposeTest {
    @get:Rule
    val compose = createComposeRule()

    private class SyncAnswerHost(scene: TestScene, val onSend: (EventRingReader) -> Unit) :
        NvRuntimeHost by FakeRuntimeHost(scene) {
        val delegate = FakeRuntimeHost(scene)
        override fun setFrameListener(listener: (io.github.nativeview.host.SceneReader, NvResourceLookup) -> Unit) =
            delegate.setFrameListener(listener)
        override fun setEmittedEventListener(listener: ((ByteArray) -> Unit)?) = delegate.setEmittedEventListener(listener)
        override fun start(source: NvSource): Int = delegate.start(source)
        override fun setViewport(widthDp: Float, heightDp: Float, density: Float): Int =
            delegate.setViewport(widthDp, heightDp, density)
        override fun setTextMeasurer(measurer: io.github.nativeview.host.NativeRuntime.TextMeasurer?): Int =
            delegate.setTextMeasurer(measurer)
        override fun render(): Boolean = delegate.render()
        override fun scrollBy(nodeId: Int, dxDp: Float, dyDp: Float): Int = delegate.scrollBy(nodeId, dxDp, dyDp)
        override fun pressHit(xDp: Float, yDp: Float): Long = delegate.pressHit(xDp, yDp)
        override fun send(write: FrameHost.EventWriter): Int {
            val st = delegate.send(write)
            onSend(delegate.rings.last())
            return st
        }
        override fun close() = delegate.close()
    }

    @Test
    fun onPostScrollDispatchesSynchronouslyWithZeroDoubleDispatchAndMountsNewRows() {
        val s = TestScene(capacity = 10)
            .node(2, 1, 0f, 0f, 200f, 200f)
            .node(3, 2, 0f, 0f, 200f, 1000f)
        val sc = s.table(NvTables.Scroll.KEY, NvTables.Scroll.WORDS)
        s.set(sc, 2, NvTables.Scroll.AXES, NvTables.Values.ScrollAxes.VERTICAL)
        s.set(s.table(NvTables.DebugId.KEY, NvTables.DebugId.WORDS), 3, NvTables.DebugId.TEST_ID, "sync-content")
        val text = s.table(NvTables.Text.KEY, NvTables.Text.WORDS)
        s.set(text, 3, NvTables.Text.TEXT, "Base")

        var mountedOnScroll = false
        lateinit var controller: NvSurfaceController
        val host = SyncAnswerHost(s) { ev ->
            if (!mountedOnScroll && ev.isEvent(NvAbi.TABLE_SCROLL, NvAbi.SCROLL_EVENT_SCROLL)) {
                mountedOnScroll = true
                // Synchronously mount a new row inside the scroll event dispatch, just like VirtualList!
                val y = ev.payloadF32(0, 1)
                s.node(4, 2, 0f, y, 200f, 40f)
                s.set(text, 4, NvTables.Text.TEXT, "MountedSync")
                s.dirty = intArrayOf(2, 4)
                controller.render()
            }
        }
        controller = NvSurfaceController(host)
        controller.start(NvSource.App("/libnv_app.so"))
        compose.setContent { NvSurface(controller, Modifier.size(200.dp, 200.dp)) }
        compose.waitForIdle()
        host.delegate.rings.clear()
        host.delegate.scrolls.clear()

        compose.mainClock.autoAdvance = false
        try {
            compose.onNodeWithTag("sync-content").performTouchInput {
                down(center)
                moveBy(Offset(0f, -80f), delayMillis = 16L)
                // Assert BEFORE up() and BEFORE advanceTimeByFrame(): onPostScroll must already have dispatched!
            }
            val syncScrollEvents = host.delegate.rings.filter { it.isEvent(NvAbi.TABLE_SCROLL, NvAbi.SCROLL_EVENT_SCROLL) }
            assertTrue("onPostScroll dispatched synchronously before any coroutine/frame tick", syncScrollEvents.isNotEmpty())
            assertTrue("synchronous render inside onPostScroll already captured new row", controller.scene[s.id(4)] != null)

            val countBeforeIdle = syncScrollEvents.size
            val lastYBeforeIdle = syncScrollEvents.last().payloadF32(0, 1)

            compose.onNodeWithTag("sync-content").performTouchInput { up() }
            // Advance frames so snapshotFlow observes the settled state.
            repeat(4) { compose.mainClock.advanceTimeByFrame() }

            val afterScrollEvents = host.delegate.rings.filter { it.isEvent(NvAbi.TABLE_SCROLL, NvAbi.SCROLL_EVENT_SCROLL) }
            val lastYAfterIdle = afterScrollEvents.last().payloadF32(0, 1)
            val dySum = host.delegate.scrolls.sumOf { it.third.toDouble() }.toFloat()
            assertEquals("zero double-dispatch: sum of deltas equals final offset", lastYAfterIdle, dySum, 0.5f)
            if (lastYAfterIdle == lastYBeforeIdle) {
                assertEquals("snapshotFlow emitted zero duplicate scroll events", countBeforeIdle, afterScrollEvents.size)
            }
        } finally {
            compose.mainClock.autoAdvance = true
        }
        compose.waitForIdle()
        compose.onNodeWithText("MountedSync").assertIsDisplayed()
    }

    @Test
    fun onPreFlingEmitsScrollPrepareWithoutSlowingFlingAndGatesOnSubscription() {
        val s = TestScene(capacity = 8)
            .node(2, 1, 0f, 0f, 200f, 200f)
            .node(3, 2, 0f, 0f, 200f, 2000f)
        val sc = s.table(NvTables.Scroll.KEY, NvTables.Scroll.WORDS)
        s.set(sc, 2, NvTables.Scroll.AXES, NvTables.Values.ScrollAxes.VERTICAL)
        s.setEvents(sc, 2, NvTables.Scroll.EVENTS_WORD,
            NvTables.Values.ScrollEventSet.SCROLL or NvTables.Values.ScrollEventSet.PREPARE)
        s.set(s.table(NvTables.DebugId.KEY, NvTables.DebugId.WORDS), 3, NvTables.DebugId.TEST_ID, "fling-content")

        val host = FakeRuntimeHost(s)
        val controller = NvSurfaceController(host)
        controller.start(NvSource.App("/libnv_app.so"))
        compose.setContent { NvSurface(controller, Modifier.size(200.dp, 200.dp)) }
        compose.waitForIdle()
        host.rings.clear()
        host.scrolls.clear()

        // Fast upward swipe (scrolls DOWN toward larger y).
        compose.onNodeWithTag("fling-content").performTouchInput { swipeUp(startY = 180f, endY = 20f, durationMillis = 60L) }
        compose.waitForIdle()

        val prepares = host.rings.filter { it.isEvent(NvAbi.TABLE_SCROLL, NvAbi.SCROLL_EVENT_PREPARE) }
        assertTrue("fling emits ScrollEvent::Prepare when subscribed", prepares.isNotEmpty())
        val p = prepares.first()
        assertEquals(s.id(2), p.node(0))
        val ry = p.payloadF32(0, 1)
        val rw = p.payloadF32(0, 2)
        val rh = p.payloadF32(0, 3)
        assertTrue("prepare rect stays within [0, 2000]: ry=$ry rh=$rh", ry >= 0f && ry + rh <= 2000.5f)
        assertEquals(200f, rw, 0.5f)
        assertTrue("prepare rect looks ahead beyond 1 viewport (200dp): rh=$rh", rh > 200f && rh <= 600.5f)

        val finalY = host.rings.last { it.isEvent(NvAbi.TABLE_SCROLL, NvAbi.SCROLL_EVENT_SCROLL) }.payloadF32(0, 1)
        assertTrue("Velocity.Zero does not slow native fling: finalY=$finalY > drag 160dp", finalY > 160f)

        // Now fling downward (scrolls UP toward y = 0).
        host.rings.clear()
        compose.onNodeWithTag("fling-content").performTouchInput { swipeDown(startY = 20f, endY = 180f, durationMillis = 60L) }
        compose.waitForIdle()
        val upPrepares = host.rings.filter { it.isEvent(NvAbi.TABLE_SCROLL, NvAbi.SCROLL_EVENT_PREPARE) }
        assertTrue("reverse fling emits ScrollEvent::Prepare", upPrepares.isNotEmpty())
        val upP = upPrepares.first()
        assertTrue("reverse prepare rect clamped to >= 0: ry=${upP.payloadF32(0, 1)}", upP.payloadF32(0, 1) >= 0f)

        // Unsubscribe PREPARE -> emits zero prepare events on fling.
        s.setEvents(sc, 2, NvTables.Scroll.EVENTS_WORD, NvTables.Values.ScrollEventSet.SCROLL)
        s.dirty = intArrayOf(2)
        compose.runOnIdle { controller.render() }
        compose.waitForIdle()
        host.rings.clear()
        compose.onNodeWithTag("fling-content").performTouchInput { swipeUp(startY = 180f, endY = 20f, durationMillis = 60L) }
        compose.waitForIdle()
        assertTrue("unsubscribed PREPARE emits zero prepare events",
            host.rings.none { it.isEvent(NvAbi.TABLE_SCROLL, NvAbi.SCROLL_EVENT_PREPARE) })
    }

    @Test
    fun overscrollBehaviorContainPreventsChainingToOuterScroller() {
        // Outer vertical scroll(2) [200x200] -> tall wrapper(3) [200x800] -> inner vertical scroll(4) [200x150] -> inner child(5) [200x200]
        val s = TestScene(capacity = 10)
            .node(2, 1, 0f, 0f, 200f, 200f)
            .node(3, 2, 0f, 0f, 200f, 800f)
            .node(4, 3, 0f, 0f, 200f, 150f)
            .node(5, 4, 0f, 0f, 200f, 200f)
        val sc = s.table(NvTables.Scroll.KEY, NvTables.Scroll.WORDS)
        s.set(sc, 2, NvTables.Scroll.AXES, NvTables.Values.ScrollAxes.VERTICAL)
        s.set(sc, 4, NvTables.Scroll.AXES, NvTables.Values.ScrollAxes.VERTICAL)
        s.set(sc, 4, NvTables.Scroll.OVERSCROLL_BEHAVIOR_Y, NvTables.Values.OverscrollBehavior.CONTAIN)
        s.set(s.table(NvTables.DebugId.KEY, NvTables.DebugId.WORDS), 5, NvTables.DebugId.TEST_ID, "inner-content")

        val host = FakeRuntimeHost(s)
        val controller = NvSurfaceController(host)
        controller.start(NvSource.App("/libnv_app.so"))
        compose.setContent { NvSurface(controller, Modifier.size(200.dp, 200.dp)) }
        compose.waitForIdle()
        host.rings.clear()
        host.scrolls.clear()

        // Swipe well past inner max scroll (50dp): CONTAIN absorbs leftover delta/fling so outer(2) never scrolls.
        compose.onNodeWithTag("inner-content").performTouchInput { swipeUp() }
        compose.waitForIdle()
        assertTrue("inner scrolled", host.scrolls.any { it.first == s.id(4) })
        assertTrue("CONTAIN blocked chaining to outer scroller", host.scrolls.none { it.first == s.id(2) })

        // Switch inner to AUTO: leftover scroll now chains to outer(2)!
        s.set(sc, 4, NvTables.Scroll.OVERSCROLL_BEHAVIOR_Y, NvTables.Values.OverscrollBehavior.AUTO)
        s.dirty = intArrayOf(4)
        compose.runOnIdle { controller.render() }
        compose.waitForIdle()
        host.scrolls.clear()
        compose.onNodeWithTag("inner-content").performTouchInput { swipeUp() }
        compose.waitForIdle()
        assertTrue("AUTO chains leftover scroll to outer scroller", host.scrolls.any { it.first == s.id(2) })
    }
}
