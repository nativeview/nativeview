package io.github.nativeview.android

import android.view.View
import android.widget.FrameLayout
import android.widget.HorizontalScrollView
import android.widget.ScrollView
import android.widget.TextView
import io.github.nativeview.host.generated.NvAbi
import io.github.nativeview.host.generated.NvRuntimeAbi
import io.github.nativeview.host.generated.NvTables
import java.util.concurrent.TimeUnit
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.robolectric.shadows.ShadowLooper

/** Synchronous mid-draw scroll layout and speculative fling `ScrollEvent::Prepare` on real Android Views. */
class NvScrollSyncTest : RendererTestBase() {
    @Test
    fun midDrawScrollSynchronouslyLaysOutNewAndMovedRowsWithoutRootPass() {
        // Frame 1: scroll(2) [200x100] -> direct rows: recycled row(3) at y=0..60, row(4) at y=60..120, spacer(5) to y=600.
        val s1 = TestScene(capacity = 12, frameId = 1L)
            .node(2, 1, 0f, 0f, 200f, 100f)
            .node(3, 2, 0f, 0f, 200f, 60f)
            .node(4, 2, 0f, 60f, 200f, 60f)
            .node(5, 2, 0f, 540f, 200f, 60f)
        s1.set(s1.table(NvTables.Scroll.KEY, NvTables.Scroll.WORDS), 2, NvTables.Scroll.AXES, NvTables.Values.ScrollAxes.VERTICAL)
        val t1 = s1.table(NvTables.Text.KEY, NvTables.Text.WORDS)
        s1.set(t1, 3, NvTables.Text.TEXT, "Row 0").set(t1, 4, NvTables.Text.TEXT, "Row 1")
        apply(s1)

        val sv = view(s1, 2) as ScrollView
        val content = sv.getChildAt(0) as FrameLayout
        // Before initial layout, synchronous scroll layout must NOT run.
        assertEquals(0, sv.width)
        assertEquals(0, view(s1, 3).width)

        layout(sv, 200, 100)
        assertEquals(200, sv.width)
        assertEquals(100, sv.height)
        assertEquals(600, content.height)
        assertEquals(0, view(s1, 3).top)
        assertEquals(60, view(s1, 3).bottom)

        // Frame 2 answered synchronously inside onScrollChangeListener (simulating computeScroll() inside drawChild()):
        // - row(3) is recycled and moved to y=180..240
        // - brand-new container row(6) at y=120..180 with nested TextView(7) at (8, 10, 180, 40)
        // - spacer(5) grows content to y=800
        // - runtime echoes scroll(2, 0f, 120f) matching the live scrollY
        val s2 = TestScene(capacity = 12, frameId = 2L)
            .node(2, 1, 0f, 0f, 200f, 100f)
            .node(3, 2, 0f, 180f, 200f, 60f)
            .node(4, 2, 0f, 60f, 200f, 60f)
            .node(5, 2, 0f, 740f, 200f, 60f)
            .node(6, 2, 0f, 120f, 200f, 60f)
            .node(7, 6, 8f, 130f, 180f, 40f)
            .scroll(2, 0f, 120f)
        s2.set(s2.table(NvTables.Scroll.KEY, NvTables.Scroll.WORDS), 2, NvTables.Scroll.AXES, NvTables.Values.ScrollAxes.VERTICAL)
        val t2 = s2.table(NvTables.Text.KEY, NvTables.Text.WORDS)
        s2.set(t2, 3, NvTables.Text.TEXT, "Row 3").set(t2, 4, NvTables.Text.TEXT, "Row 1").set(t2, 7, NvTables.Text.TEXT, "Row 2")
        s2.dirty = intArrayOf(2, 6, 7)
        s2.moved = intArrayOf(3, 5)

        host.answer = {
            host.answer = null
            apply(s2)
        }
        // Trigger scroll listener synchronously without running any subsequent measure/layout on root or sv!
        sv.scrollTo(0, 120)

        val newRow = view(s2, 6)
        val nestedLabel = view(s2, 7) as TextView
        val movedRow = view(s2, 3)

        assertEquals("content resized synchronously", 800, content.height)
        assertEquals("new row width laid out immediately", 200, newRow.width)
        assertEquals("new row height laid out immediately", 60, newRow.height)
        assertEquals(0, newRow.left)
        assertEquals(120, newRow.top)
        assertEquals(200, newRow.right)
        assertEquals(180, newRow.bottom)

        assertEquals("nested child width laid out immediately", 180, nestedLabel.width)
        assertEquals("nested child height laid out immediately", 40, nestedLabel.height)
        assertEquals(8, nestedLabel.left)
        assertEquals(10, nestedLabel.top)
        assertEquals(188, nestedLabel.right)
        assertEquals(50, nestedLabel.bottom)

        assertEquals("recycled row moved immediately without stale bounds", 180, movedRow.top)
        assertEquals(240, movedRow.bottom)
        assertEquals(200, movedRow.width)
        assertEquals(60, movedRow.height)

        // Verify applyScrollOffsets did NOT arm a stale OnLayoutChangeListener that fights an advancing fling:
        sv.scrollTo(0, 180)
        layout(sv, 200, 100)
        assertEquals("fling offset must not snap back to stale 120 on next layout", 180, sv.scrollY)
    }

    @Test
    fun positionedCanvasGrandchildrenAndBothAxesLayOutSynchronously() {
        // PositionedCanvas VirtualList pattern: scroll(2) -> canvas(3) [constant 200x1000] -> rows.
        val s1 = TestScene(capacity = 12, frameId = 1L)
            .node(2, 1, 0f, 0f, 200f, 100f)
            .node(3, 2, 0f, 0f, 500f, 1000f)
            .node(4, 3, 0f, 0f, 200f, 50f)
        s1.set(s1.table(NvTables.Scroll.KEY, NvTables.Scroll.WORDS), 2, NvTables.Scroll.AXES, NvTables.Values.ScrollAxes.BOTH)
        apply(s1)

        val outer = view(s1, 2) as ScrollView
        layout(outer, 200, 100)
        val inner = outer.getChildAt(0) as HorizontalScrollView
        val content = inner.getChildAt(0) as FrameLayout
        assertEquals(1000, inner.height)
        assertEquals(500, content.width)
        assertEquals(1000, content.height)

        // Frame 2: canvas(3) is UNMOVED and SAME SIZE, only adds grandchild row(5) and moves grandchild row(4)!
        val s2 = TestScene(capacity = 12, frameId = 2L)
            .node(2, 1, 0f, 0f, 200f, 100f)
            .node(3, 2, 0f, 0f, 500f, 1000f)
            .node(4, 3, 40f, 200f, 200f, 50f)
            .node(5, 3, 20f, 260f, 220f, 70f)
        s2.set(s2.table(NvTables.Scroll.KEY, NvTables.Scroll.WORDS), 2, NvTables.Scroll.AXES, NvTables.Values.ScrollAxes.BOTH)
        s2.dirty = intArrayOf(3, 5)
        s2.moved = intArrayOf(4)
        apply(s2)

        // No root/outer layout call performed after apply(s2)!
        val movedGrandchild = view(s2, 4)
        val addedGrandchild = view(s2, 5)
        assertEquals(40, movedGrandchild.left)
        assertEquals(200, movedGrandchild.top)
        assertEquals(240, movedGrandchild.right)
        assertEquals(250, movedGrandchild.bottom)

        assertEquals(20, addedGrandchild.left)
        assertEquals(260, addedGrandchild.top)
        assertEquals(240, addedGrandchild.right)
        assertEquals(330, addedGrandchild.bottom)
        assertEquals(500, content.width)
        assertEquals(1000, content.height)
        assertEquals(1000, inner.height)
    }

    /** While a scroll view animates, it tells its listener every step twice. */
    @Test
    fun theRuntimeIsWhereAFlingIs() {
        val s = TestScene(capacity = 12, frameId = 1L)
            .node(2, 1, 0f, 0f, 200f, 100f).node(3, 2, 0f, 0f, 200f, 3000f)
            .node(4, 1, 0f, 100f, 200f, 100f).node(5, 4, 0f, 100f, 3000f, 100f)
        val scroll = s.table(NvTables.Scroll.KEY, NvTables.Scroll.WORDS)
        s.set(scroll, 2, NvTables.Scroll.AXES, NvTables.Values.ScrollAxes.VERTICAL)
        s.set(scroll, 4, NvTables.Scroll.AXES, NvTables.Values.ScrollAxes.HORIZONTAL)
        apply(s)
        val down = view(s, 2) as ScrollView
        val across = view(s, 4) as HorizontalScrollView
        for (view in listOf(down, across)) {
            layout(view, 200, 100)
            host.rings.clear()
            if (view === down) down.fling(4000) else across.fling(4000)
            repeat(200) { view.computeScroll(); ShadowLooper.idleMainLooper(16L, TimeUnit.MILLISECONDS) }
            val at = view.scrollX.toFloat() to view.scrollY.toFloat()
            assertTrue("$at", at.first + at.second > 200f)
            assertEquals(at, host.offsets[s.id(if (view === down) 2 else 4)])
            assertEquals(host.scrolls().distinct(), host.scrolls())
        }
    }

    /** The app goes somewhere else, or its content gets shorter, while Android is in the middle of telling a step. */
    @Test
    fun theRuntimeIsWhereAFlingIsAfterTheAppMovedTheList() {
        for ((height, target) in listOf(3000f to 500f, 160f to 60f)) {
            fun scene(frame: Long, height: Float) = TestScene(capacity = 6, frameId = frame)
                .node(2, 1, 0f, 0f, 200f, 100f).node(3, 2, 0f, 0f, 200f, height)
                .also { it.set(it.table(NvTables.Scroll.KEY, NvTables.Scroll.WORDS), 2, NvTables.Scroll.AXES, NvTables.Values.ScrollAxes.VERTICAL) }
            val s = scene(1L, 3000f)
            val id = s.id(2)
            apply(s)
            val view = view(s, 2) as ScrollView
            layout(view, 200, 100)
            host.offsets.clear()
            host.answer = {
                if (view.scrollY > 100) {
                    host.answer = null
                    host.offsets[id] = 0f to target
                    apply(scene(2L, height).scroll(2, 0f, target).also { it.dirty = intArrayOf(2, 3) })
                }
            }
            view.fling(4000)
            repeat(200) { view.computeScroll(); ShadowLooper.idleMainLooper(16L, TimeUnit.MILLISECONDS) }
            assertNull("the app moved the list", host.answer)
            assertEquals(0f to view.scrollY.toFloat(), host.offsets[id])
            renderer.apply(scene(3L, 3000f).scroll(2, 0f, 0f).also { it.dirty = intArrayOf(2, 3) }.reader(), host)
        }
    }

    /** Android moves a view to the end of its content by itself. The runtime was there before, and has told the app. */
    @Test
    fun aViewThatIsPulledBackToItsEndTellsNobody() {
        val vertical = NvTables.Values.ScrollAxes.VERTICAL
        val horizontal = NvTables.Values.ScrollAxes.HORIZONTAL
        for (axes in listOf(vertical, horizontal)) for ((length, room) in listOf(500f to 200f, 500f to 240f, 2000f to 1700f, 100f to 240f)) {
            fun scene(frame: Long, length: Float, room: Float) = TestScene(capacity = 6, frameId = frame).also {
                if (axes == vertical) it.node(2, 1, 0f, 0f, 200f, room).node(3, 2, 0f, 0f, 200f, length)
                else it.node(2, 1, 0f, 0f, room, 200f).node(3, 2, 0f, 0f, length, 200f)
                it.set(it.table(NvTables.Scroll.KEY, NvTables.Scroll.WORDS), 2, NvTables.Scroll.AXES, axes)
            }
            fun TestScene.at(offset: Float) = if (axes == vertical) scroll(2, 0f, offset) else scroll(2, offset, 0f)
            fun lay(view: View, room: Float) = if (axes == vertical) layout(view, 200, room.toInt()) else layout(view, room.toInt(), 200)
            val s = scene(1L, 2000f, 200f)
            apply(s)
            val view = view(s, 2)
            lay(view, 200f)
            if (axes == vertical) view.scrollTo(0, 700) else view.scrollTo(700, 0)
            host.offsets.clear()
            host.rings.clear()
            // The runtime is at the new end already.
            val end = minOf(700f, maxOf(0f, length - room))
            apply(scene(2L, length, room).at(end).also { it.dirty = intArrayOf(2, 3) })
            lay(view, room)
            val what = "axes $axes, $length in $room"
            assertEquals(what, end.toInt(), view.scrollX + view.scrollY)
            assertEquals(what, emptyMap<Int, Pair<Float, Float>>(), host.offsets)
            assertEquals(what, emptyList<Any>(), host.scrolls())
            // And people go on from there.
            view.scrollTo(0, 0)
            assertEquals(what, if (end > 0f) 1 else 0, host.scrolls().size)
            renderer.clear()
        }
    }

    /** The runtime cut a step off, because its content was still shorter. The next step puts that right. */
    @Test
    fun aStepThatTheRuntimeDidNotTakeIsMadeUpByTheNextOne() {
        val s = TestScene(capacity = 12, frameId = 1L)
            .node(2, 1, 0f, 0f, 200f, 100f).node(3, 2, 0f, 0f, 200f, 3000f)
            .node(4, 1, 0f, 100f, 200f, 100f).node(5, 4, 0f, 100f, 3000f, 100f)
        val scroll = s.table(NvTables.Scroll.KEY, NvTables.Scroll.WORDS)
        s.set(scroll, 2, NvTables.Scroll.AXES, NvTables.Values.ScrollAxes.VERTICAL)
        s.set(scroll, 4, NvTables.Scroll.AXES, NvTables.Values.ScrollAxes.HORIZONTAL)
        apply(s)
        val down = view(s, 2)
        val across = view(s, 4)
        for (view in listOf(down, across)) {
            layout(view, 200, 100)
            val id = s.id(if (view === down) 2 else 4)
            fun go(to: Int) = if (view === down) view.scrollTo(0, to) else view.scrollTo(to, 0)
            fun at(offset: Float) = if (view === down) 0f to offset else offset to 0f
            go(150)
            assertEquals(at(150f), host.offsets[id])
            host.offsets[id] = at(40f)
            go(180)
            assertEquals(at(180f), host.offsets[id])
        }
    }

    /** A frame that asks for another place is on the screen after the next layout. What Android does in between is no step. */
    @Test
    fun aPlaceThatTheAppAskedForIsNotLostInTheLayoutBeforeIt() {
        fun scene(frame: Long, length: Float, room: Float) = TestScene(capacity = 6, frameId = frame)
            .node(2, 1, 0f, 0f, 200f, room).node(3, 2, 0f, 0f, 200f, length)
            .also { it.set(it.table(NvTables.Scroll.KEY, NvTables.Scroll.WORDS), 2, NvTables.Scroll.AXES, NvTables.Values.ScrollAxes.VERTICAL) }
        val s = scene(1L, 2000f, 200f)
        apply(s)
        val view = view(s, 2) as ScrollView
        layout(view, 200, 200)
        view.scrollTo(0, 900)
        host.offsets.clear()
        host.rings.clear()
        apply(scene(2L, 1000f, 300f).scroll(2, 0f, 400f).also { it.dirty = intArrayOf(2, 3) })
        layout(view, 200, 300)
        assertEquals(400, view.scrollY)
        assertEquals(emptyMap<Int, Pair<Float, Float>>(), host.offsets)
        assertEquals(emptyList<Any>(), host.scrolls())
    }

    /** From right to left, an offset counts from the right end, also when the view gets wider. */
    @Test
    fun aViewFromRightToLeftTellsItsPlaceFromTheRight() {
        fun scene(frame: Long, room: Float, at: Float) = TestScene(capacity = 6, frameId = frame)
            .node(2, 1, 0f, 0f, room, 100f).node(3, 2, room - 2000f, 0f, 2000f, 100f).scroll(2, at, 0f)
            .also {
                it.set(it.table(NvTables.Scroll.KEY, NvTables.Scroll.WORDS), 2, NvTables.Scroll.AXES, NvTables.Values.ScrollAxes.HORIZONTAL)
                it.set(it.table(NvTables.Layout.KEY, NvTables.Layout.WORDS), 2, NvTables.Layout.DIRECTION, NvTables.Values.Direction.RTL)
                it.layoutDirection(2, NvRuntimeAbi.LAYOUT_DIR_RTL)
            }
        val s = scene(1L, 200f, 0f)
        apply(s)
        val view = view(s, 2) as HorizontalScrollView
        layout(view, 200, 100)
        assertEquals(1800, view.scrollX)
        host.offsets.clear()
        // The window grows. The view is at its start before and after that.
        apply(scene(2L, 500f, 0f).also { it.dirty = intArrayOf(2, 3) })
        layout(view, 500, 100)
        assertEquals(1500, view.scrollX)
        assertEquals(emptyMap<Int, Pair<Float, Float>>(), host.offsets)
        view.scrollTo(1300, 0)
        assertEquals(-200f to 0f, host.offsets[s.id(2)])
        assertEquals(listOf(-200f to 0f), host.scrolls())
    }

    /** The keyboard comes, and Android scrolls so that the focused field stays in sight. That is a step like any other. */
    @Test
    fun aViewThatBringsTheFocusIntoSightTells() {
        val s = TestScene(capacity = 6, frameId = 1L).node(2, 1, 0f, 0f, 200f, 400f).node(3, 2, 0f, 300f, 200f, 60f).node(4, 2, 0f, 1940f, 200f, 60f)
        s.set(s.table(NvTables.Scroll.KEY, NvTables.Scroll.WORDS), 2, NvTables.Scroll.AXES, NvTables.Values.ScrollAxes.VERTICAL)
        apply(s)
        val view = view(s, 2) as ScrollView
        layout(view, 200, 400)
        val field = view(s, 3)
        field.isFocusableInTouchMode = true
        assertTrue(field.requestFocus())
        host.offsets.clear()
        layout(view, 200, 200)
        assertTrue("${view.scrollY}", view.scrollY >= 160)
        assertEquals(0f to view.scrollY.toFloat(), host.offsets[s.id(2)])
    }

    @Test
    fun flingEmitsBoundedScrollPrepareOnlyWhenSubscribedAndEnabled() {
        fun buildScrollScene(frame: Long, axes: Int, listenPrepare: Boolean, disabled: Boolean = false): TestScene {
            val s = TestScene(capacity = 8, frameId = frame)
                .node(2, 1, 0f, 0f, 200f, 100f)
                .node(3, 2, 0f, 0f, 1200f, 1500f)
            val sc = s.table(NvTables.Scroll.KEY, NvTables.Scroll.WORDS)
            s.set(sc, 2, NvTables.Scroll.AXES, axes)
            val mask = NvTables.Values.ScrollEventSet.SCROLL or (if (listenPrepare) NvTables.Values.ScrollEventSet.PREPARE else 0)
            s.setEvents(sc, 2, NvTables.Scroll.EVENTS_WORD, mask)
            if (disabled) {
                s.set(s.table(NvTables.Interaction.KEY, NvTables.Interaction.WORDS), 2, NvTables.Interaction.DISABLED, 1)
            }
            return s
        }
        fun prepares() = host.rings.filter { it.isEvent(NvAbi.TABLE_SCROLL, NvAbi.SCROLL_EVENT_PREPARE) }

        // 1. Vertical fling down & up with PREPARE subscribed.
        val s1 = buildScrollScene(1L, NvTables.Values.ScrollAxes.VERTICAL, listenPrepare = true)
        apply(s1)
        val sv = view(s1, 2) as ScrollView
        layout(sv, 200, 100)
        sv.scrollTo(0, 400)
        host.rings.clear()

        sv.fling(4000)
        assertEquals("downward fling emits one ScrollEvent::Prepare", 1, prepares().size)
        val downEv = prepares()[0]
        assertEquals(s1.id(2), downEv.node(0))
        assertEquals(0f, downEv.payloadF32(0, 0), 0.5f)
        assertEquals(400f, downEv.payloadF32(0, 1), 0.5f)
        assertEquals(200f, downEv.payloadF32(0, 2), 0.5f)
        assertEquals("1 viewport + 2 viewports lookahead = 300dp", 300f, downEv.payloadF32(0, 3), 0.5f)

        host.rings.clear()
        sv.fling(-4000)
        assertEquals("upward fling emits one ScrollEvent::Prepare", 1, prepares().size)
        val upEv = prepares()[0]
        assertEquals("upward lookahead starts 2 viewports above offset 400", 200f, upEv.payloadF32(0, 1), 0.5f)
        assertEquals(300f, upEv.payloadF32(0, 3), 0.5f)

        // Near bottom clamps to content height (1500).
        sv.scrollTo(0, 1350)
        host.rings.clear()
        sv.fling(4000)
        assertEquals(1, prepares().size)
        assertEquals(1350f, prepares()[0].payloadF32(0, 1), 0.5f)
        assertEquals(150f, prepares()[0].payloadF32(0, 3), 0.5f)

        // 2. Unsubscribed PREPARE emits nothing.
        apply(buildScrollScene(2L, NvTables.Values.ScrollAxes.VERTICAL, listenPrepare = false).also { it.dirty = intArrayOf(2) })
        host.rings.clear()
        sv.fling(4000)
        assertTrue("unsubscribed PREPARE emits zero events", prepares().isEmpty())

        // 3. Disabled scroll container with PREPARE emits nothing.
        apply(buildScrollScene(3L, NvTables.Values.ScrollAxes.VERTICAL, listenPrepare = true, disabled = true).also { it.dirty = intArrayOf(2) })
        host.rings.clear()
        sv.fling(4000)
        assertTrue("disabled scroller emits zero prepare events", prepares().isEmpty())

        // 4. Horizontal fling emits horizontal lookahead rect.
        val s4 = buildScrollScene(4L, NvTables.Values.ScrollAxes.HORIZONTAL, listenPrepare = true).also { it.dirty = intArrayOf(2) }
        apply(s4)
        val hsv = view(s4, 2) as HorizontalScrollView
        layout(hsv, 200, 100)
        hsv.scrollTo(100, 0)
        host.rings.clear()
        hsv.fling(4000)
        assertEquals(1, prepares().size)
        assertEquals(100f, prepares()[0].payloadF32(0, 0), 0.5f)
        assertEquals(0f, prepares()[0].payloadF32(0, 1), 0.5f)
        assertEquals("horizontal 1 vp + 2 vp lookahead = 600dp", 600f, prepares()[0].payloadF32(0, 2), 0.5f)
        assertEquals(100f, prepares()[0].payloadF32(0, 3), 0.5f)
    }

    @Test
    fun non1xDensityMidDrawLayoutAndFlingPrepareUsePxAndDpRespectively() {
        renderer.setDensity(2.5f)
        val s1 = TestScene(capacity = 10, frameId = 1L)
            .node(2, 1, 0f, 0f, 200f, 100f)
            .node(3, 2, 0f, 0f, 200f, 60f)
            .node(4, 2, 0f, 540f, 200f, 60f)
        val sc1 = s1.table(NvTables.Scroll.KEY, NvTables.Scroll.WORDS)
        s1.set(sc1, 2, NvTables.Scroll.AXES, NvTables.Values.ScrollAxes.VERTICAL)
        s1.setEvents(sc1, 2, NvTables.Scroll.EVENTS_WORD,
            NvTables.Values.ScrollEventSet.SCROLL or NvTables.Values.ScrollEventSet.PREPARE)
        apply(s1)

        val sv = view(s1, 2) as ScrollView
        val content = sv.getChildAt(0) as FrameLayout
        // 200dp x 100dp at 2.5x density = 500px x 250px; 600dp content = 1500px.
        layout(sv, 500, 250)
        assertEquals(1500, content.height)

        val s2 = TestScene(capacity = 10, frameId = 2L)
            .node(2, 1, 0f, 0f, 200f, 100f)
            .node(3, 2, 0f, 0f, 200f, 60f)
            .node(4, 2, 0f, 740f, 200f, 60f)
            .node(5, 2, 0f, 120f, 200f, 60f)
            .scroll(2, 0f, 120f)
        val sc2 = s2.table(NvTables.Scroll.KEY, NvTables.Scroll.WORDS)
        s2.set(sc2, 2, NvTables.Scroll.AXES, NvTables.Values.ScrollAxes.VERTICAL)
        s2.setEvents(sc2, 2, NvTables.Scroll.EVENTS_WORD,
            NvTables.Values.ScrollEventSet.SCROLL or NvTables.Values.ScrollEventSet.PREPARE)
        s2.dirty = intArrayOf(2, 5)
        s2.moved = intArrayOf(4)

        host.answer = {
            host.answer = null
            apply(s2)
        }
        sv.scrollTo(0, 300) // 120dp * 2.5 = 300px

        val newRow = view(s2, 5)
        assertEquals("content grew to 800dp = 2000px synchronously", 2000, content.height)
        assertEquals(500, newRow.width)
        assertEquals(150, newRow.height)
        assertEquals(300, newRow.top)
        assertEquals(450, newRow.bottom)

        fun prepares() = host.rings.filter { it.isEvent(NvAbi.TABLE_SCROLL, NvAbi.SCROLL_EVENT_PREPARE) }
        host.rings.clear()
        sv.fling(5000) // 5000px/s = 2000dp/s
        assertEquals(1, prepares().size)
        val ev = prepares()[0]
        assertEquals(0f, ev.payloadF32(0, 0), 0.5f)
        assertEquals("prepare ry is in dp (120dp, not 300px)", 120f, ev.payloadF32(0, 1), 0.5f)
        assertEquals("prepare rw is in dp (200dp)", 200f, ev.payloadF32(0, 2), 0.5f)
        assertEquals("prepare rh is in dp (100 + 200 = 300dp)", 300f, ev.payloadF32(0, 3), 0.5f)

        // At bottom boundary (700dp = 1750px), downward fling emits zero prepare events.
        sv.scrollTo(0, 1750)
        host.rings.clear()
        sv.fling(5000)
        assertTrue("boundary fling emits zero prepare events", prepares().isEmpty())
    }

    @Test
    fun anchorAdjustedScrollToAppliesSynchronouslyMidDrawAndDefersWhenOuterResized() {
        val s1 = TestScene(capacity = 12, frameId = 1L)
            .node(2, 1, 0f, 0f, 200f, 100f)
            .node(3, 2, 0f, 0f, 200f, 60f)
            .node(4, 2, 0f, 540f, 200f, 60f)
        s1.set(s1.table(NvTables.Scroll.KEY, NvTables.Scroll.WORDS), 2, NvTables.Scroll.AXES, NvTables.Values.ScrollAxes.VERTICAL)
        apply(s1)

        val sv = view(s1, 2) as ScrollView
        val content = sv.getChildAt(0) as FrameLayout
        layout(sv, 200, 100)

        // Frame 2 answered synchronously mid-draw: mounts row(5), grows content to 900 (so outer.isLayoutRequested()
        // becomes true), and emits an anchor-corrected scrollY=155 (different from live 120).
        val s2 = TestScene(capacity = 12, frameId = 2L)
            .node(2, 1, 0f, 0f, 200f, 100f)
            .node(3, 2, 0f, 0f, 200f, 60f)
            .node(4, 2, 0f, 840f, 200f, 60f)
            .node(5, 2, 0f, 120f, 200f, 60f)
            .scroll(2, 0f, 155f)
        s2.set(s2.table(NvTables.Scroll.KEY, NvTables.Scroll.WORDS), 2, NvTables.Scroll.AXES, NvTables.Values.ScrollAxes.VERTICAL)
        s2.dirty = intArrayOf(2, 5)
        s2.moved = intArrayOf(4)

        host.answer = {
            host.answer = null
            apply(s2)
        }
        sv.scrollTo(0, 120)

        assertEquals("content resized synchronously", 900, content.height)
        assertEquals("new row laid out synchronously", 120, view(s2, 5).top)
        assertEquals("anchor-corrected scrollY applied synchronously without deferring", 155, sv.scrollY)

        // Advance user scroll and run next layout: must not snap back to stale 155.
        sv.scrollTo(0, 220)
        layout(sv, 200, 100)
        assertEquals("no stale pending listener snapped scroll back", 220, sv.scrollY)

        // Frame 3 resizes outer ScrollView (200x100 -> 200x200), adds row(6), and requests scrollY=300:
        // must NOT lay out inner against stale 200x100 bounds or apply scrollTo early; defers until outer layout.
        val s3 = TestScene(capacity = 12, frameId = 3L)
            .node(2, 1, 0f, 0f, 200f, 200f)
            .node(3, 2, 0f, 0f, 200f, 60f)
            .node(4, 2, 0f, 840f, 200f, 60f)
            .node(5, 2, 0f, 120f, 200f, 60f)
            .node(6, 2, 0f, 200f, 200f, 60f)
            .scroll(2, 0f, 300f)
        s3.set(s3.table(NvTables.Scroll.KEY, NvTables.Scroll.WORDS), 2, NvTables.Scroll.AXES, NvTables.Values.ScrollAxes.VERTICAL)
        s3.dirty = intArrayOf(2, 6)
        apply(s3)

        assertEquals("resized outer defers scrollTo until outer lays out", 220, sv.scrollY)
        assertEquals("resized outer skips inner-only layout against stale bounds", 0, view(s3, 6).height)
        layout(sv, 200, 200)
        assertEquals("deferred scrollTo applies once resized outer lays out", 300, sv.scrollY)
        assertEquals(60, view(s3, 6).height)
    }

    @Test
    fun nestedScrollViewsLayOutSynchronouslyWithoutStaleOuterBounds() {
        // Outer scroll(2) [200x200] -> inner scroll(3) [200x100 at y=50] -> row(4), innerSpacer(5) + outerSpacer(6).
        val s1 = TestScene(capacity = 12, frameId = 1L)
            .node(2, 1, 0f, 0f, 200f, 200f)
            .node(3, 2, 0f, 50f, 200f, 100f)
            .node(4, 3, 0f, 50f, 200f, 60f)
            .node(5, 3, 0f, 390f, 200f, 60f)
            .node(6, 2, 0f, 740f, 200f, 60f)
        val sc1 = s1.table(NvTables.Scroll.KEY, NvTables.Scroll.WORDS)
        s1.set(sc1, 2, NvTables.Scroll.AXES, NvTables.Values.ScrollAxes.VERTICAL)
        s1.set(sc1, 3, NvTables.Scroll.AXES, NvTables.Values.ScrollAxes.VERTICAL)
        apply(s1)

        val outer = view(s1, 2) as ScrollView
        val inner = view(s1, 3) as ScrollView
        val innerContent = inner.getChildAt(0) as FrameLayout
        layout(outer, 200, 200)
        assertEquals(50, inner.top)
        assertEquals(100, inner.height)
        assertEquals(400, innerContent.height)

        // Frame 2: only inner scroll(3) mounts row(7); outer(2) is unchanged.
        val s2 = TestScene(capacity = 12, frameId = 2L)
            .node(2, 1, 0f, 0f, 200f, 200f)
            .node(3, 2, 0f, 50f, 200f, 100f)
            .node(4, 3, 0f, 50f, 200f, 60f)
            .node(5, 3, 0f, 390f, 200f, 60f)
            .node(6, 2, 0f, 740f, 200f, 60f)
            .node(7, 3, 0f, 110f, 200f, 60f)
        val sc2 = s2.table(NvTables.Scroll.KEY, NvTables.Scroll.WORDS)
        s2.set(sc2, 2, NvTables.Scroll.AXES, NvTables.Values.ScrollAxes.VERTICAL)
        s2.set(sc2, 3, NvTables.Scroll.AXES, NvTables.Values.ScrollAxes.VERTICAL)
        s2.dirty = intArrayOf(3, 7)
        apply(s2)

        assertEquals(60, view(s2, 7).top)
        assertEquals(120, view(s2, 7).bottom)
        assertEquals(200, view(s2, 7).width)

        // Frame 3: BOTH outer(2) and inner(3) dirty in same pass — inner(3) moves to y=80 and resizes to 200x140,
        // while also mounting row(8) and growing inner content to 500. Outer lays out inner to its new 140 height.
        val s3 = TestScene(capacity = 12, frameId = 3L)
            .node(2, 1, 0f, 0f, 200f, 200f)
            .node(3, 2, 0f, 80f, 200f, 140f)
            .node(4, 3, 0f, 80f, 200f, 60f)
            .node(5, 3, 0f, 520f, 200f, 60f)
            .node(6, 2, 0f, 740f, 200f, 60f)
            .node(7, 3, 0f, 140f, 200f, 60f)
            .node(8, 3, 0f, 200f, 200f, 60f)
        val sc3 = s3.table(NvTables.Scroll.KEY, NvTables.Scroll.WORDS)
        s3.set(sc3, 2, NvTables.Scroll.AXES, NvTables.Values.ScrollAxes.VERTICAL)
        s3.set(sc3, 3, NvTables.Scroll.AXES, NvTables.Values.ScrollAxes.VERTICAL)
        s3.dirty = intArrayOf(3, 8)
        s3.moved = intArrayOf(3, 4, 5, 7)
        apply(s3)

        assertEquals("outer laid out inner at new top=80", 80, inner.top)
        assertEquals("outer laid out inner at new height=140", 140, inner.height)
        assertEquals("inner content grew to 500 synchronously", 500, innerContent.height)
        assertEquals("inner row(8) laid out synchronously", 120, view(s3, 8).top)
        assertEquals(180, view(s3, 8).bottom)
        assertEquals(200, view(s3, 8).width)
    }
}
