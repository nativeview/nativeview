package io.github.nativeview.compose

import androidx.compose.foundation.layout.size
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.swipeDown
import androidx.compose.ui.test.swipeLeft
import androidx.compose.ui.test.swipeRight
import androidx.compose.ui.test.swipeUp
import androidx.compose.ui.unit.LayoutDirection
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
        override fun scrollTo(nodeId: Int, xDp: Float, yDp: Float): Int = delegate.scrollTo(nodeId, xDp, yDp)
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
            assertEquals("the runtime is where the app was told", lastYAfterIdle, host.delegate.scrolls.last().third)
            assertEquals("no place is told twice", host.delegate.scrolls.distinct(), host.delegate.scrolls)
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
        val offsetBeforeReverseFling = finalY
        host.rings.clear()
        compose.onNodeWithTag("fling-content").performTouchInput { swipeDown(startY = 20f, endY = 180f, durationMillis = 60L) }
        compose.waitForIdle()
        val upPrepIdx = host.rings.indexOfFirst { it.isEvent(NvAbi.TABLE_SCROLL, NvAbi.SCROLL_EVENT_PREPARE) }
        assertTrue("reverse fling emits ScrollEvent::Prepare", upPrepIdx >= 0)
        val upP = host.rings[upPrepIdx]
        val upRy = upP.payloadF32(0, 1)
        val upRh = upP.payloadF32(0, 3)
        val offsetAtReverseFlingStart = host.rings.subList(0, upPrepIdx)
            .lastOrNull { it.isEvent(NvAbi.TABLE_SCROLL, NvAbi.SCROLL_EVENT_SCROLL) }
            ?.payloadF32(0, 1) ?: offsetBeforeReverseFling
        assertTrue("reverse prepare rect starts above pre-fling offset: ry=$upRy < $offsetBeforeReverseFling",
            upRy < offsetBeforeReverseFling && upRy < offsetAtReverseFlingStart)
        assertTrue("reverse prepare rect clamped to >= 0: ry=$upRy", upRy >= 0f)
        assertTrue("reverse prepare rect extends upward beyond 1 viewport: rh=$upRh", upRh > 200f && upRh <= 600.5f)
        assertEquals("reverse prepare rect ends at bottom of current viewport",
            offsetAtReverseFlingStart + 200f, upRy + upRh, 2f)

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

    @Test
    fun rtlHorizontalFlingEmitsPrepareInScrollDirection() {
        val s = TestScene(capacity = 8)
            .node(2, 1, 0f, 0f, 200f, 200f)
            .node(3, 2, 0f, 0f, 2000f, 200f)
        val sc = s.table(NvTables.Scroll.KEY, NvTables.Scroll.WORDS)
        s.set(sc, 2, NvTables.Scroll.AXES, NvTables.Values.ScrollAxes.HORIZONTAL)
        s.setEvents(sc, 2, NvTables.Scroll.EVENTS_WORD,
            NvTables.Values.ScrollEventSet.SCROLL or NvTables.Values.ScrollEventSet.PREPARE)
        s.set(s.table(NvTables.DebugId.KEY, NvTables.DebugId.WORDS), 3, NvTables.DebugId.TEST_ID, "rtl-h-content")

        val host = FakeRuntimeHost(s)
        val controller = NvSurfaceController(host)
        controller.start(NvSource.App("/libnv_app.so"))
        compose.setContent {
            CompositionLocalProvider(LocalLayoutDirection provides LayoutDirection.Rtl) {
                NvSurface(controller, Modifier.size(200.dp, 200.dp))
            }
        }
        compose.waitForIdle()
        host.rings.clear()
        host.scrolls.clear()

        // In RTL, swiping right advances horizontal scroll offset forward from 0 toward larger x.
        compose.onNodeWithTag("rtl-h-content").performTouchInput { swipeRight(startX = 20f, endX = 180f, durationMillis = 60L) }
        compose.waitForIdle()

        val fwdIdx = host.rings.indexOfFirst { it.isEvent(NvAbi.TABLE_SCROLL, NvAbi.SCROLL_EVENT_PREPARE) }
        assertTrue("RTL forward fling emits ScrollEvent::Prepare", fwdIdx >= 0)
        val fwdP = host.rings[fwdIdx]
        val fwdRx = fwdP.payloadF32(0, 0)
        val fwdRw = fwdP.payloadF32(0, 2)
        val fwdOffset = host.rings.subList(0, fwdIdx)
            .lastOrNull { it.isEvent(NvAbi.TABLE_SCROLL, NvAbi.SCROLL_EVENT_SCROLL) }
            ?.payloadF32(0, 0) ?: 0f
        assertEquals("RTL forward prepare starts at fling-start offset", fwdOffset, fwdRx, 2f)
        assertTrue("RTL forward prepare looks ahead beyond 1 viewport: rw=$fwdRw", fwdRw > 200f && fwdRw <= 600.5f)
        assertTrue("RTL forward prepare stays within [0, 2000]", fwdRx + fwdRw <= 2000.5f)
        val finalX = host.rings.last { it.isEvent(NvAbi.TABLE_SCROLL, NvAbi.SCROLL_EVENT_SCROLL) }.payloadF32(0, 0)
        assertTrue("RTL forward fling advances scroll offset: finalX=$finalX", finalX > 160f)

        // Reverse RTL fling (swiping left returns toward x = 0).
        host.rings.clear()
        compose.onNodeWithTag("rtl-h-content").performTouchInput { swipeLeft(startX = 180f, endX = 20f, durationMillis = 60L) }
        compose.waitForIdle()

        val revIdx = host.rings.indexOfFirst { it.isEvent(NvAbi.TABLE_SCROLL, NvAbi.SCROLL_EVENT_PREPARE) }
        assertTrue("RTL reverse fling emits ScrollEvent::Prepare", revIdx >= 0)
        val revP = host.rings[revIdx]
        val revRx = revP.payloadF32(0, 0)
        val revRw = revP.payloadF32(0, 2)
        val revOffset = host.rings.subList(0, revIdx)
            .lastOrNull { it.isEvent(NvAbi.TABLE_SCROLL, NvAbi.SCROLL_EVENT_SCROLL) }
            ?.payloadF32(0, 0) ?: finalX
        assertTrue("RTL reverse prepare extends backward: rx=$revRx < $revOffset", revRx < revOffset && revRx >= 0f)
        assertTrue("RTL reverse prepare looks ahead beyond 1 viewport: rw=$revRw", revRw > 200f && revRw <= 600.5f)
    }

    @Test
    fun nestedSameAxisInnerFlingDoesNotEmitSpuriousOuterPrepare() {
        // Outer vertical scroll(2) [200x200] -> wrapper(3) [200x2000] ->
        //   inner vertical scroll(4) [200x120 at y=0..120] -> inner child(5) [200x1600]
        //   outer sibling(6) [200x80 at y=120..200]
        val s = TestScene(capacity = 10)
            .node(2, 1, 0f, 0f, 200f, 200f)
            .node(3, 2, 0f, 0f, 200f, 2000f)
            .node(4, 3, 0f, 0f, 200f, 120f)
            .node(5, 4, 0f, 0f, 200f, 1600f)
            .node(6, 3, 0f, 120f, 200f, 80f)
        val sc = s.table(NvTables.Scroll.KEY, NvTables.Scroll.WORDS)
        val mask = NvTables.Values.ScrollEventSet.SCROLL or NvTables.Values.ScrollEventSet.PREPARE
        s.set(sc, 2, NvTables.Scroll.AXES, NvTables.Values.ScrollAxes.VERTICAL)
        s.setEvents(sc, 2, NvTables.Scroll.EVENTS_WORD, mask)
        s.set(sc, 4, NvTables.Scroll.AXES, NvTables.Values.ScrollAxes.VERTICAL)
        s.setEvents(sc, 4, NvTables.Scroll.EVENTS_WORD, mask)
        val dbg = s.table(NvTables.DebugId.KEY, NvTables.DebugId.WORDS)
        s.set(dbg, 5, NvTables.DebugId.TEST_ID, "nested-inner-content")
        s.set(dbg, 6, NvTables.DebugId.TEST_ID, "nested-outer-handle")

        val host = FakeRuntimeHost(s)
        val controller = NvSurfaceController(host)
        controller.start(NvSource.App("/libnv_app.so"))
        compose.setContent { NvSurface(controller, Modifier.size(200.dp, 200.dp)) }
        compose.waitForIdle()
        host.rings.clear()
        host.scrolls.clear()

        // Fling inner scroller (well within its 1480dp travel so it does not chain to outer).
        compose.onNodeWithTag("nested-inner-content").performTouchInput {
            swipeUp(startY = 100f, endY = 20f, durationMillis = 60L)
        }
        compose.waitForIdle()

        val innerPrepares = host.rings.filter { it.isEvent(NvAbi.TABLE_SCROLL, NvAbi.SCROLL_EVENT_PREPARE) }
        assertTrue("inner scroller emits ScrollEvent::Prepare on its own fling",
            innerPrepares.any { it.node(0) == s.id(4) })
        assertTrue("outer scroller must NOT emit spurious ScrollEvent::Prepare on inner fling",
            innerPrepares.none { it.node(0) == s.id(2) })
        assertTrue("outer scroller did not scroll", host.scrolls.none { it.first == s.id(2) })

        // Fling outer scroller directly via its sibling handle: outer DOES emit ScrollEvent::Prepare.
        host.rings.clear()
        host.scrolls.clear()
        compose.onNodeWithTag("nested-outer-handle").performTouchInput {
            swipeUp(startY = 70f, endY = 10f, durationMillis = 60L)
        }
        compose.waitForIdle()

        val outerPrepares = host.rings.filter { it.isEvent(NvAbi.TABLE_SCROLL, NvAbi.SCROLL_EVENT_PREPARE) }
        assertTrue("outer scroller emits ScrollEvent::Prepare when flung directly",
            outerPrepares.any { it.node(0) == s.id(2) })
        assertTrue("inner scroller must NOT emit ScrollEvent::Prepare on outer fling",
            outerPrepares.none { it.node(0) == s.id(4) })
    }
}
