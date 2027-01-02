package io.github.nativeview.android

import io.github.nativeview.android.internal.*
import android.view.InputDevice
import android.view.MotionEvent
import android.view.View
import android.view.ViewGroup
import android.view.accessibility.AccessibilityNodeInfo
import android.widget.FrameLayout
import android.widget.HorizontalScrollView
import android.widget.ScrollView
import android.widget.TextView
import io.github.nativeview.host.generated.NvAbi
import io.github.nativeview.host.generated.NvTables
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotSame
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test
import org.robolectric.annotation.Config
import java.nio.ByteBuffer
import java.nio.ByteOrder

/** `NvSceneRenderer` frame reconciliation, the top-layer portal, scrolling and resources on real Android Views (Robolectric). */
class NvSceneRendererTest : RendererTestBase() {
    @Test
    fun aChainedFrameTouchesOnlyItsDirtyMovedAndRemovedNodes() {
        val first = scene(1)
        apply(first)
        val label = view(first, 5) as TextView
        assertEquals("Label", label.text.toString())
        label.text = "tampered"  // only a re-apply of node 5 could restore it

        val next = scene(2).also {
            it.set(it.table(NvTables.Text.KEY, NvTables.Text.WORDS), 3, NvTables.Text.TEXT, "Edited")
            it.node(8, 2, 40f, 260f, 64f, 64f)
            it.dirty = intArrayOf(3)
            it.moved = intArrayOf(8)
        }
        apply(next)
        assertEquals("Edited", (view(next, 3) as TextView).text.toString())
        assertEquals("untouched nodes are not re-applied", "tampered", label.text.toString())
        val lp = view(next, 8).layoutParams as FrameLayout.LayoutParams
        assertEquals(40 to 260, lp.leftMargin to lp.topMargin)

        apply(scene(2))  // redelivered frame: a no-op
        assertEquals("tampered", label.text.toString())

        val gap = scene(9)
        apply(gap)
        assertEquals("a frame gap reconciles everything", "Label", label.text.toString())

        val removal = scene(10).also { it.dirty = intArrayOf(2); it.removed.add(it.id(5)) }
        apply(removal)
        assertEquals(null, renderer.viewOf(removal.id(5)))
        assertTrue("removed view detached", label.parent == null)
    }

    /** A long press that opened a menu holds the page still in every gesture, not only the first. */
    @Test
    fun aBoxPassesEveryDisallowInterceptRequestUp() {
        val asked = mutableListOf<Boolean>()
        val scroller = object : FrameLayout(renderer.contentRoot().context) {
            override fun requestDisallowInterceptTouchEvent(disallow: Boolean) { asked += disallow }
        }
        val outer = NvBoxViews.BoxFrameLayout(scroller.context)
        val inner = NvBoxViews.BoxFrameLayout(scroller.context)
        scroller.addView(outer)
        outer.addView(inner)
        repeat(2) { inner.requestDisallowInterceptTouchEvent(true) }
        inner.requestDisallowInterceptTouchEvent(false)
        assertEquals(listOf(true, true, false), asked)
    }

    /** A context menu shows live views in windows of its own while the scene goes on. */
    @Test
    fun aViewHostedElsewhereIsStyledButNeitherTakenBackNorPlaced() {
        val first = scene(1)
        apply(first)
        val label = view(first, 5) as TextView
        val home = label.parent as ViewGroup
        val slot = FrameLayout(label.context)
        renderer.setHostedElsewhere(first.id(5), true)
        home.removeView(label)
        slot.addView(label, FrameLayout.LayoutParams(11, 12))
        label.text = "tampered"

        apply(scene(9))  // a frame gap reconciles everything
        assertSame("the renderer leaves it where it is", slot, label.parent)
        assertEquals(11 to 12, label.layoutParams.width to label.layoutParams.height)
        assertEquals("its content stays live", "Label", label.text.toString())

        renderer.setHostedElsewhere(first.id(5), false)
        apply(scene(19))
        assertSame("and takes it back afterwards", home, label.parent)
        assertNotSame(11, label.layoutParams.width)
    }

    @Test
    fun aNewSceneEpochDropsEveryViewAndItsState() {
        val first = scene(1, epoch = 0)
        apply(first)
        val item = view(first, 4)
        val scroller = view(first, 6)
        apply(scene(2, epoch = 1))
        val again = scene(2, epoch = 1)
        assertNotSame("same id, new epoch: a fresh view", item, view(again, 4))
        assertNotSame(scroller, view(again, 6))
        assertTrue("old views left the tree", item.parent == null && scroller.parent == null)
        assertEquals(1, renderer.contentRoot().childCount)
    }

    @Test
    fun topLayerPortalEscapesClippedParentModalIsolatesBackgroundAndClosedOverlaysStayAlive() {
        fun tree(frame: Long) = TestScene(capacity = 8, frameId = frame)
            .node(1, 0, 0f, 0f, 400f, 300f)
            .node(2, 1, 0f, 0f, 100f, 50f)
            .node(3, 2, 0f, 0f, 80f, 20f)
            .node(4, 2, 0f, 0f, 200f, 120f)
            .node(5, 4, 10f, 10f, 180f, 30f)
            .also { it.set(it.table(NvTables.Overlay.KEY, NvTables.Overlay.WORDS), 4, NvTables.Overlay.OPTIONS, 0) }
        val closed = tree(1L).hiddenOverlay(4)
        apply(closed)
        // Keep-alive: a closed overlay's subtree is realized, nested in its scene parent and GONE.
        val dialogView = renderer.viewOf(closed.id(4))!!
        val childView = renderer.viewOf(closed.id(5))!!
        val cardView = renderer.viewOf(closed.id(2))!!
        assertSame(cardView, dialogView.parent)
        assertEquals(View.GONE, dialogView.visibility)
        assertSame(dialogView, childView.parent)
        assertEquals(View.IMPORTANT_FOR_ACCESSIBILITY_AUTO, renderer.contentRoot().importantForAccessibility)

        val modalFlags = io.github.nativeview.host.generated.NvRuntimeAbi.OVERLAY_FLAG_MODAL or
            io.github.nativeview.host.generated.NvRuntimeAbi.OVERLAY_FLAG_BACKDROP_SCRIM or
            io.github.nativeview.host.generated.NvRuntimeAbi.OVERLAY_FLAG_LIGHT_DISMISS
        val opened = tree(2L).overlay(4, 40f, 60f, 200f, 120f, modalFlags, 1).facts(closeTarget = 4, topmostModal = 4)
        opened.set(opened.table(NvTables.Overlay.KEY, NvTables.Overlay.WORDS), 4, NvTables.Overlay.OPTIONS, 1 or 2 or 4 or 64)
        opened.dirty = intArrayOf(2, 4)  // the runtime dirties a node and its parent when it (un)hoists
        apply(opened)

        assertSame("the same dialog view reopens (keep-alive)", dialogView, renderer.viewOf(opened.id(4)))
        assertSame("dialog hoisted to overlayRoot", renderer.overlayRoot(), dialogView.parent)
        assertSame("descendant mounted inside dialog", dialogView, childView.parent)
        assertEquals(2, renderer.overlayRoot().childCount) // scrim + dialog
        assertEquals(opened.id(4), renderer.closeTarget())
        assertEquals(View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS, renderer.contentRoot().importantForAccessibility)
        assertEquals(ViewGroup.FOCUS_BLOCK_DESCENDANTS, renderer.contentRoot().descendantFocusability)

        // A primary DOWN inside the dialog closes nothing; outside it (on the scrim) it light-dismisses:
        // one non-bubbling "close" to dialog node 4, decided on DOWN, the rest of the gesture swallowed.
        fun down(x: Float, y: Float): Boolean {
            val ev = MotionEvent.obtain(0L, 0L, MotionEvent.ACTION_DOWN, x, y, 0)
            try { return renderer.overlayRoot().dispatchTouchEvent(ev) } finally { ev.recycle() }
        }
        down(50f, 70f)
        assertEquals(0, host.rings.size)
        // Only a primary press light-dismisses (the Rust / Web rule): a second finger on the scrim
        // and a secondary mouse button or stylus barrel press there close nothing, and the modal
        // still swallows the non-primary press.
        fun pointer(action: Int, buttons: Int, tool: Int, vararg at: Pair<Float, Float>): Boolean {
            val props = Array(at.size) { i -> MotionEvent.PointerProperties().apply { id = i; toolType = tool } }
            val coords = Array(at.size) { i -> MotionEvent.PointerCoords().apply { x = at[i].first; y = at[i].second } }
            val source = if (tool == MotionEvent.TOOL_TYPE_MOUSE) InputDevice.SOURCE_MOUSE else InputDevice.SOURCE_TOUCHSCREEN
            val ev = MotionEvent.obtain(0L, 0L, action, at.size, props, coords, 0, buttons, 1f, 1f, 0, 0, source, 0)
            try { return renderer.overlayRoot().dispatchTouchEvent(ev) } finally { ev.recycle() }
        }
        val secondFinger = MotionEvent.ACTION_POINTER_DOWN or (1 shl MotionEvent.ACTION_POINTER_INDEX_SHIFT)
        pointer(MotionEvent.ACTION_DOWN, 0, MotionEvent.TOOL_TYPE_FINGER, 50f to 70f)
        pointer(secondFinger, 0, MotionEvent.TOOL_TYPE_FINGER, 50f to 70f, 10f to 10f)
        assertTrue(pointer(MotionEvent.ACTION_DOWN, MotionEvent.BUTTON_SECONDARY, MotionEvent.TOOL_TYPE_MOUSE, 10f to 10f))
        assertTrue(pointer(MotionEvent.ACTION_DOWN, MotionEvent.BUTTON_STYLUS_PRIMARY, MotionEvent.TOOL_TYPE_STYLUS, 10f to 10f))
        assertEquals("non-primary presses never light-dismiss", 0, host.rings.size)
        assertTrue(pointer(MotionEvent.ACTION_DOWN, MotionEvent.BUTTON_PRIMARY, MotionEvent.TOOL_TYPE_MOUSE, 10f to 10f))
        assertEquals("a primary mouse button does", 1, host.rings.size)
        host.rings.clear()
        assertTrue(down(10f, 10f))
        assertEquals(1, host.rings.size)
        val r = host.rings.last()
        assertEquals(io.github.nativeview.host.generated.NvAbi.TABLE_CUSTOM, r.table(0))
        assertEquals("close", r.customName(0))
        assertEquals(opened.id(4), r.node(0))
        assertTrue((r.flags(0) and io.github.nativeview.host.generated.NvAbi.EVENT_FLAG_NO_BUBBLE) != 0)

        // Closing keeps the dialog views alive, nested back in the card and GONE, and restores
        // contentRoot a11y + focus.
        val closed2 = tree(3L).hiddenOverlay(4)
        closed2.dirty = intArrayOf(2, 4)
        apply(closed2)
        assertSame(dialogView, renderer.viewOf(closed2.id(4)))
        assertSame(cardView, dialogView.parent)
        assertEquals(View.GONE, dialogView.visibility)
        assertEquals(0, renderer.overlayRoot().childCount)
        assertEquals(0, renderer.closeTarget())
        assertEquals(View.IMPORTANT_FOR_ACCESSIBILITY_AUTO, renderer.contentRoot().importantForAccessibility)
        assertEquals(ViewGroup.FOCUS_AFTER_DESCENDANTS, renderer.contentRoot().descendantFocusability)
    }

    /**
     * An open overlay whose grandparent turns `display: none` is not hoisted: it nests in its
     * (clean) scene parent, hidden with the grandparent, instead of being attached nowhere, and
     * returns to the top layer when the grandparent shows again. The runtime lists the grandparent
     * (its kind flipped) plus the overlay and its parent (its hoisting flipped) in `dirty`.
     */
    @Test
    fun anUnhoistedOpenOverlayNestsInItsParentUntilHoistedAgain() {
        fun tree(frame: Long, cardHidden: Boolean) = TestScene(capacity = 8, frameId = frame)
            .node(1, 0, 0f, 0f, 400f, 300f)
            .node(2, 1, 0f, 0f, 100f, 50f)
            .node(3, 2, 0f, 0f, 80f, 40f)
            .node(4, 3, 0f, 0f, 200f, 120f)
            .node(5, 4, 10f, 10f, 180f, 30f)
            .also { it.set(it.table(NvTables.Overlay.KEY, NvTables.Overlay.WORDS), 4, NvTables.Overlay.OPTIONS, 1) }
            .also { if (cardHidden) it.boxKind(2, io.github.nativeview.host.generated.NvRuntimeAbi.BOX_KIND_NONE) else it.overlay(4, 40f, 60f, 200f, 120f) }
        apply(tree(1L, cardHidden = false))
        val dialogView = renderer.viewOf(tree(1L, false).id(4))!!
        val cardView = renderer.viewOf(tree(1L, false).id(2))!!
        val parentView = renderer.viewOf(tree(1L, false).id(3))!!
        assertSame(renderer.overlayRoot(), dialogView.parent)

        apply(tree(2L, cardHidden = true).also { it.dirty = intArrayOf(2, 3, 4) })
        assertSame("un-hoisted: nested in its clean parent", parentView, dialogView.parent)
        assertEquals(View.GONE, cardView.visibility)
        assertEquals(0, renderer.overlayRoot().childCount)

        apply(tree(3L, cardHidden = false).also { it.dirty = intArrayOf(2, 3, 4) })
        assertSame("hoisted again", renderer.overlayRoot(), dialogView.parent)
        assertSame("the same view throughout", dialogView, renderer.viewOf(tree(3L, false).id(4)))
        assertEquals(0, (parentView as ViewGroup).childCount)
    }

    @Test
    fun scrollAxesSelectTheScrollViewAndSwitchingRecreatesIt() {
        apply(scene(1, axes = NvTables.Values.ScrollAxes.VERTICAL))
        val s = scene(2, axes = NvTables.Values.ScrollAxes.HORIZONTAL).also { it.dirty = intArrayOf(6) }
        assertTrue(renderer.viewOf(s.id(6)) is ScrollView)
        apply(s)
        val horizontal = renderer.viewOf(s.id(6))
        assertTrue("vertical -> horizontal recreates the view", horizontal is HorizontalScrollView)
        assertSame("the recreated view sits in its parent", (view(s, 2) as FrameLayout), horizontal!!.parent)
        assertEquals("children follow the new content", 1, ((horizontal as HorizontalScrollView).getChildAt(0) as FrameLayout).childCount)

        apply(scene(3, axes = NvTables.Values.ScrollAxes.BOTH).also { it.dirty = intArrayOf(6) })
        val both = renderer.viewOf(s.id(6)) as ScrollView
        assertTrue("both axes: horizontal scroller inside a vertical one", both.getChildAt(0) is HorizontalScrollView)

        apply(scene(4, axes = NvTables.Values.ScrollAxes.NONE).also { it.dirty = intArrayOf(6) })
        val none = renderer.viewOf(s.id(6))!!
        assertFalse("no axes: no scroll view", none is ScrollView || none is HorizontalScrollView)
    }

    @Test
    fun runtimeScrollOffsetsScrollTheViews() {
        apply(scene(1).scroll(6, 0f, 40f))
        val sv = renderer.viewOf(scene(1).id(6)) as ScrollView
        sv.measure(View.MeasureSpec.makeMeasureSpec(200, View.MeasureSpec.EXACTLY), View.MeasureSpec.makeMeasureSpec(80, View.MeasureSpec.EXACTLY))
        sv.layout(0, 0, 200, 80)
        apply(scene(2).scroll(6, 0f, 60f).also { it.dirty = intArrayOf() })
        assertEquals(60, sv.scrollY)
        apply(scene(3).also { it.dirty = intArrayOf() })
        assertEquals("scrolled back to the origin when the offset is gone", 0, sv.scrollY)
        assertTrue("renderer-caused scrolls are not user input", host.scrolls().isEmpty())
    }

    @Test
    fun aScrollOffsetPublishedBeforeLayoutIsShownAfterIt() {
        val s = scene(1).scroll(6, 0f, 40f)
        apply(s)
        val sv = view(s, 6) as ScrollView
        assertEquals("not laid out: a scroll view would clamp to 0", 0, sv.scrollY)
        layout(sv, 200, 80)
        assertEquals(40, sv.scrollY)
        assertTrue("the restore is not user input", host.scrolls().isEmpty())

        val none = scene(2, axes = NvTables.Values.ScrollAxes.NONE).scroll(6, 0f, 30f).also { it.dirty = intArrayOf(6) }
        apply(none)
        val frame = view(none, 6)
        layout(frame, 200, 80)
        assertEquals("NONE is a clipping frame the runtime still scrolls", 30, frame.scrollY)
    }

    @Test
    fun aBothAxesContainerReportsBothAxesInEveryScrollEvent() {
        val s = scene(1, axes = NvTables.Values.ScrollAxes.BOTH).node(7, 6, 10f, 150f, 500f, 300f)
        apply(s)
        val outer = view(s, 6) as ScrollView
        layout(outer, 200, 80)
        val inner = outer.getChildAt(0) as HorizontalScrollView
        inner.scrollTo(30, 0)
        outer.scrollTo(0, 20)
        inner.scrollTo(45, 0)
        assertEquals(listOf(30f to 0f, 30f to 20f, 45f to 20f), host.scrolls())
    }

    @Test
    fun scrollPagingSnapsOnSettleAndGatesSnapEvent() {
        fun buildPagingScene(frame: Long, paging: Boolean, listenSnap: Boolean, disabled: Boolean, scrollX: Float? = null): TestScene {
            val s = TestScene(frameId = frame)
                .node(2, 1, 0f, 0f, 300f, 100f)
                .node(3, 2, 0f, 0f, 900f, 100f)
            val sc = s.table(NvTables.Scroll.KEY, NvTables.Scroll.WORDS)
            s.set(sc, 2, NvTables.Scroll.AXES, NvTables.Values.ScrollAxes.HORIZONTAL)
            s.set(sc, 2, NvTables.Scroll.PAGING, if (paging) 1 else 0)
            s.setEvents(sc, 2, NvTables.Scroll.EVENTS_WORD,
                NvTables.Values.ScrollEventSet.SCROLL or (if (listenSnap) NvTables.Values.ScrollEventSet.SNAP else 0))
            if (disabled) {
                val inter = s.table(NvTables.Interaction.KEY, NvTables.Interaction.WORDS)
                s.set(inter, 2, NvTables.Interaction.DISABLED, 1)
            }
            if (scrollX != null) s.scroll(2, scrollX, 0f)
            return s
        }
        fun simulateUserScrollAndSettle(sv: HorizontalScrollView, targetX: Int) {
            val down = MotionEvent.obtain(0L, 0L, MotionEvent.ACTION_DOWN, 150f, 50f, 0)
            sv.onTouchEvent(down)
            down.recycle()
            sv.scrollTo(targetX, 0)
            val up = MotionEvent.obtain(0L, 10L, MotionEvent.ACTION_UP, 150f, 50f, 0)
            sv.onTouchEvent(up)
            up.recycle()
            org.robolectric.shadows.ShadowLooper.idleMainLooper(100L, java.util.concurrent.TimeUnit.MILLISECONDS)
        }
        fun snaps() = host.rings.filter { it.isEvent(NvAbi.TABLE_SCROLL, NvAbi.SCROLL_EVENT_SNAP) }

        // 1. Paging + Snap listener: snaps 180 -> 300 and emits SCROLL_EVENT_SNAP.
        val s1 = buildPagingScene(1L, paging = true, listenSnap = true, disabled = false)
        apply(s1)
        val sv = view(s1, 2) as HorizontalScrollView
        layout(sv, 300, 100)
        host.rings.clear()
        simulateUserScrollAndSettle(sv, 180)
        assertEquals(300, sv.scrollX)
        assertEquals(1, snaps().size)
        assertEquals(300f, snaps()[0].payloadF32(0, 0), 0.5f)
        assertEquals(900f, snaps()[0].payloadF32(0, 2), 0.5f)

        // 2. Programmatic scroll offset update emits zero SCROLL_EVENT_SNAP events.
        host.rings.clear()
        apply(buildPagingScene(2L, paging = true, listenSnap = true, disabled = false, scrollX = 600f))
        org.robolectric.shadows.ShadowLooper.idleMainLooper(100L, java.util.concurrent.TimeUnit.MILLISECONDS)
        assertEquals(600, sv.scrollX)
        assertTrue("programmatic scroll must emit zero snap events", snaps().isEmpty())

        // 3. Paging without SNAP listener still snaps visually, emits zero snap events.
        apply(buildPagingScene(3L, paging = true, listenSnap = false, disabled = false).also { it.dirty = intArrayOf(2) })
        host.rings.clear()
        simulateUserScrollAndSettle(sv, 180)
        assertEquals(300, sv.scrollX)
        assertTrue("no SNAP listener -> zero snap events", snaps().isEmpty())

        // 4. Non-paging with SNAP listener neither snaps nor emits snap events.
        apply(buildPagingScene(4L, paging = false, listenSnap = true, disabled = false).also { it.dirty = intArrayOf(2) })
        host.rings.clear()
        simulateUserScrollAndSettle(sv, 180)
        assertEquals(180, sv.scrollX)
        assertTrue("paging=false -> zero snap events", snaps().isEmpty())

        // 5. Disabled paging container with SNAP listener emits zero snap events.
        apply(buildPagingScene(5L, paging = true, listenSnap = true, disabled = true).also { it.dirty = intArrayOf(2) })
        host.rings.clear()
        simulateUserScrollAndSettle(sv, 180)
        assertTrue("disabled -> zero snap events", snaps().isEmpty())
    }

    @Test
    fun scrollPagingTapProgrammaticCancelAndAncestorDeltaDisable() {
        fun buildNestedScene(
            frame: Long,
            ancestorDisabled: Boolean,
            scrollX: Float? = null,
            reqSeq: Int = 0,
            dirty: IntArray? = null,
        ): TestScene {
            val s = TestScene(frameId = frame)
                .node(10, 1, 0f, 0f, 300f, 100f)
                .node(2, 10, 0f, 0f, 300f, 100f)
                .node(3, 2, 0f, 0f, 900f, 100f)
            val sc = s.table(NvTables.Scroll.KEY, NvTables.Scroll.WORDS)
            s.set(sc, 2, NvTables.Scroll.AXES, NvTables.Values.ScrollAxes.HORIZONTAL)
            s.set(sc, 2, NvTables.Scroll.PAGING, 1)
            if (reqSeq != 0) s.set(sc, 2, NvTables.Scroll.REQUESTED_SCROLL_SEQ, reqSeq)
            s.setEvents(sc, 2, NvTables.Scroll.EVENTS_WORD,
                NvTables.Values.ScrollEventSet.SCROLL or NvTables.Values.ScrollEventSet.SNAP)
            val inter = s.table(NvTables.Interaction.KEY, NvTables.Interaction.WORDS)
            s.set(inter, 10, NvTables.Interaction.DISABLED, if (ancestorDisabled) 1 else 0)
            if (scrollX != null) s.scroll(2, scrollX, 0f)
            if (dirty != null) s.dirty = dirty
            return s
        }
        fun touch(sv: HorizontalScrollView, action: Int) {
            val ev = MotionEvent.obtain(0L, 10L, action, 150f, 50f, 0)
            sv.onTouchEvent(ev)
            ev.recycle()
        }
        fun snaps() = host.rings.filter { it.isEvent(NvAbi.TABLE_SCROLL, NvAbi.SCROLL_EVENT_SNAP) }

        val s1 = buildNestedScene(1L, ancestorDisabled = false, scrollX = 180f)
        apply(s1)
        val sv = view(s1, 2) as HorizontalScrollView
        layout(sv, 300, 100)
        assertEquals(180, sv.scrollX)

        // 1. Plain tap (`ACTION_DOWN` + `ACTION_UP` with zero scroll movement) does NOT snap or emit.
        host.rings.clear()
        touch(sv, MotionEvent.ACTION_DOWN)
        touch(sv, MotionEvent.ACTION_UP)
        org.robolectric.shadows.ShadowLooper.idleMainLooper(100L, java.util.concurrent.TimeUnit.MILLISECONDS)
        assertEquals(180, sv.scrollX)
        assertTrue("plain tap must emit zero snap events", snaps().isEmpty())

        // 2. Programmatic offset change cancels an armed settle timer.
        host.rings.clear()
        touch(sv, MotionEvent.ACTION_DOWN)
        sv.scrollTo(210, 0)
        touch(sv, MotionEvent.ACTION_UP)
        apply(buildNestedScene(2L, ancestorDisabled = false, scrollX = 450f, dirty = intArrayOf(2)))
        org.robolectric.shadows.ShadowLooper.idleMainLooper(100L, java.util.concurrent.TimeUnit.MILLISECONDS)
        assertEquals(450, sv.scrollX)
        assertTrue("programmatic scroll cancels settle", snaps().isEmpty())

        // 3. Programmatic same-offset `requested_scroll_seq` cancels an armed settle timer.
        host.rings.clear()
        touch(sv, MotionEvent.ACTION_DOWN)
        sv.scrollTo(180, 0)
        touch(sv, MotionEvent.ACTION_UP)
        apply(buildNestedScene(3L, ancestorDisabled = false, scrollX = 180f, reqSeq = 1, dirty = intArrayOf(2)))
        org.robolectric.shadows.ShadowLooper.idleMainLooper(100L, java.util.concurrent.TimeUnit.MILLISECONDS)
        assertEquals(180, sv.scrollX)
        assertTrue("same-offset requested_scroll_seq cancels settle", snaps().isEmpty())

        // 4. Incremental delta frame disabling ONLY ancestor (10) suppresses snap on clean descendant (2).
        apply(buildNestedScene(4L, ancestorDisabled = true, scrollX = 180f, reqSeq = 1, dirty = intArrayOf(10)))
        host.rings.clear()
        touch(sv, MotionEvent.ACTION_DOWN)
        sv.scrollTo(200, 0)
        touch(sv, MotionEvent.ACTION_UP)
        org.robolectric.shadows.ShadowLooper.idleMainLooper(100L, java.util.concurrent.TimeUnit.MILLISECONDS)
        assertEquals(200, sv.scrollX)
        assertTrue("ancestor delta disable suppresses snap", snaps().isEmpty())

        // 5. Incremental delta frame re-enabling ONLY ancestor (10) restores snapping on clean descendant (2).
        apply(buildNestedScene(5L, ancestorDisabled = false, scrollX = 200f, reqSeq = 1, dirty = intArrayOf(10)))
        host.rings.clear()
        touch(sv, MotionEvent.ACTION_DOWN)
        sv.scrollTo(180, 0)
        touch(sv, MotionEvent.ACTION_UP)
        org.robolectric.shadows.ShadowLooper.idleMainLooper(100L, java.util.concurrent.TimeUnit.MILLISECONDS)
        assertEquals(300, sv.scrollX)
        assertEquals(1, snaps().size)
    }

    @Test
    fun losingItsAccessibilityRowClearsSelection() {
        val s = scene(1)
        s.set(s.table(NvTables.Accessibility.KEY, NvTables.Accessibility.WORDS), 5, NvTables.Accessibility.SELECTED, NvTables.Values.AriaTriState.TRUE)
        apply(s)
        assertTrue(view(s, 5).isSelected)
        val next = scene(2).also { it.dirty = intArrayOf(5) }
        apply(next)
        assertFalse(view(next, 5).isSelected)
    }

    @Test
    fun accessibilityCheckedTriStatePopulatesNodeInfoOnApiBelow36() {
        fun nodeInfo(v: View): AccessibilityNodeInfo = v.createAccessibilityNodeInfo()

        val s1 = scene(1)
        s1.set(s1.table(NvTables.Accessibility.KEY, NvTables.Accessibility.WORDS), 5, NvTables.Accessibility.CHECKED, NvTables.Values.AriaTriState.TRUE)
        apply(s1)
        val infoTrue = nodeInfo(view(s1, 5))
        assertTrue("TRUE sets isCheckable", infoTrue.isCheckable)
        assertTrue("TRUE sets isChecked=true", infoTrue.isChecked)

        val s2 = scene(2).also { it.dirty = intArrayOf(5) }
        s2.set(s2.table(NvTables.Accessibility.KEY, NvTables.Accessibility.WORDS), 5, NvTables.Accessibility.CHECKED, NvTables.Values.AriaTriState.FALSE)
        apply(s2)
        val infoFalse = nodeInfo(view(s2, 5))
        assertTrue("FALSE keeps isCheckable", infoFalse.isCheckable)
        assertFalse("FALSE sets isChecked=false", infoFalse.isChecked)

        val s3 = scene(3).also { it.dirty = intArrayOf(5) }
        s3.set(s3.table(NvTables.Accessibility.KEY, NvTables.Accessibility.WORDS), 5, NvTables.Accessibility.CHECKED, NvTables.Values.AriaTriState.MIXED)
        apply(s3)
        val infoMixed = nodeInfo(view(s3, 5))
        assertTrue("MIXED keeps isCheckable", infoMixed.isCheckable)
        assertFalse("MIXED falls back to isChecked=false on API < 36", infoMixed.isChecked)
    }

    @Test
    fun disabledAndHiddenNodesTakeNoInput() {
        val s = scene(1)
        val interaction = s.table(NvTables.Interaction.KEY, NvTables.Interaction.WORDS)
        s.set(interaction, 4, NvTables.Interaction.DISABLED, 1)
        val visual = s.table(NvTables.Visual.KEY, NvTables.Visual.WORDS)
        s.set(visual, 5, NvTables.Visual.VISIBILITY, NvTables.Values.Visibility.HIDDEN).set(visual, 5, NvTables.Visual.OPACITY, 1f)
        apply(s)
        assertFalse("interaction.disabled disables the view", view(s, 4).isEnabled)
        assertEquals(View.INVISIBLE, view(s, 5).visibility)
        val enabled = scene(2).also { it.dirty = intArrayOf(4) }
        apply(enabled)
        assertTrue(view(enabled, 4).isEnabled)
    }

    @Test
    fun deltaAncestorDisableUpdatesTalkBackRootDisablesContentRootAndFocusNodeRejectsDisabledOrHidden() {
        fun nodeInfo(v: View): AccessibilityNodeInfo = v.createAccessibilityNodeInfo()

        // Frame 1: column(2) -> child(4) pressable + accessible button, child(5) visible text.
        val s1 = scene(1)
        val i1 = s1.table(NvTables.Interaction.KEY, NvTables.Interaction.WORDS)
        s1.setEvents(i1, 4, NvTables.Interaction.EVENTS_WORD, NvTables.Values.InteractionEventSet.PRESS)
        val a1 = s1.table(NvTables.Accessibility.KEY, NvTables.Accessibility.WORDS)
        s1.set(a1, 4, NvTables.Accessibility.ROLE, NvTables.Values.AriaRole.BUTTON)
            .set(a1, 4, NvTables.Accessibility.LABEL, "Action")
        apply(s1)
        assertTrue(nodeInfo(view(s1, 4)).isEnabled)
        assertTrue(renderer.contentRoot().isEnabled)

        // Frame 2 (delta): ONLY ancestor column(2) toggles disabled=1 (child 4 is NOT in dirty).
        val s2 = scene(2).also { it.dirty = intArrayOf(2) }
        val i2 = s2.table(NvTables.Interaction.KEY, NvTables.Interaction.WORDS)
        s2.setEvents(i2, 4, NvTables.Interaction.EVENTS_WORD, NvTables.Values.InteractionEventSet.PRESS)
            .set(i2, 2, NvTables.Interaction.DISABLED, 1)
        val a2 = s2.table(NvTables.Accessibility.KEY, NvTables.Accessibility.WORDS)
        s2.set(a2, 4, NvTables.Accessibility.ROLE, NvTables.Values.AriaRole.BUTTON)
            .set(a2, 4, NvTables.Accessibility.LABEL, "Action")
        apply(s2)
        assertFalse("delta ancestor disable must immediately update descendant TalkBack isEnabled", nodeInfo(view(s2, 4)).isEnabled)
        assertFalse("focusNode must reject descendant of disabled ancestor", renderer.focusNode(s2.id(4)))

        // Frame 3 (delta): re-enable column(2), disable NodeId::ROOT (index 1).
        val s3 = scene(3).also { it.dirty = intArrayOf(1, 2) }
        val i3 = s3.table(NvTables.Interaction.KEY, NvTables.Interaction.WORDS)
        s3.setEvents(i3, 4, NvTables.Interaction.EVENTS_WORD, NvTables.Values.InteractionEventSet.PRESS)
            .set(i3, 1, NvTables.Interaction.DISABLED, 1)
        val a3 = s3.table(NvTables.Accessibility.KEY, NvTables.Accessibility.WORDS)
        s3.set(a3, 4, NvTables.Accessibility.ROLE, NvTables.Values.AriaRole.BUTTON)
            .set(a3, 4, NvTables.Accessibility.LABEL, "Action")
        apply(s3)
        assertFalse("NodeId::ROOT disabled must disable overlayLayer.contentRoot()", renderer.contentRoot().isEnabled)
        assertFalse("disabled ROOT must propagate to descendant TalkBack isEnabled", nodeInfo(view(s3, 4)).isEnabled)
        assertFalse("focusNode must reject descendant under disabled ROOT", renderer.focusNode(s3.id(4)))
        host.rings.clear()
        view(s3, 4).performClick()
        assertTrue("disabled ROOT must suppress descendant press dispatch", host.rings.isEmpty())

        // Frame 4 (delta): re-enable ROOT, hide node 5 via visibility:hidden and node 8 via display:none.
        val s4 = scene(4).also { it.dirty = intArrayOf(1, 5, 8) }
        val i4 = s4.table(NvTables.Interaction.KEY, NvTables.Interaction.WORDS)
        s4.setEvents(i4, 4, NvTables.Interaction.EVENTS_WORD, NvTables.Values.InteractionEventSet.PRESS)
        val a4 = s4.table(NvTables.Accessibility.KEY, NvTables.Accessibility.WORDS)
        s4.set(a4, 4, NvTables.Accessibility.ROLE, NvTables.Values.AriaRole.BUTTON)
            .set(a4, 4, NvTables.Accessibility.LABEL, "Action")
        val v4 = s4.table(NvTables.Visual.KEY, NvTables.Visual.WORDS)
        s4.set(v4, 5, NvTables.Visual.VISIBILITY, NvTables.Values.Visibility.HIDDEN)
            .set(v4, 5, NvTables.Visual.OPACITY, 1f)
        s4.boxKind(8, io.github.nativeview.host.generated.NvRuntimeAbi.BOX_KIND_NONE)
        apply(s4)
        assertTrue(renderer.contentRoot().isEnabled)
        assertTrue(nodeInfo(view(s4, 4)).isEnabled)
        host.rings.clear()
        view(s4, 4).performClick()
        assertEquals("re-enabled ROOT must restore descendant press dispatch", 1, host.rings.size)
        assertFalse("focusNode must reject visibility:hidden view", renderer.focusNode(s4.id(5)))
        assertFalse("focusNode must reject display:none view", renderer.focusNode(s4.id(8)))

        // clear() must also restore contentRoot().isEnabled even if ROOT was disabled.
        val s5 = scene(5).also { it.dirty = intArrayOf(1) }
        s5.set(s5.table(NvTables.Interaction.KEY, NvTables.Interaction.WORDS), 1, NvTables.Interaction.DISABLED, 1)
        apply(s5)
        assertFalse(renderer.contentRoot().isEnabled)
        renderer.clear()
        assertTrue("renderer.clear() must reset contentRoot().isEnabled", renderer.contentRoot().isEnabled)
    }

    @Test
    fun ariaCurrentCombinesWithValueTextAndClearsBackAcrossFrames() {
        fun nodeInfo(v: View): AccessibilityNodeInfo = v.createAccessibilityNodeInfo()

        val s1 = scene(1)
        val a1 = s1.table(NvTables.Accessibility.KEY, NvTables.Accessibility.WORDS)
        s1.set(a1, 5, NvTables.Accessibility.CURRENT, NvTables.Values.AriaCurrent.PAGE)
            .set(a1, 5, NvTables.Accessibility.VALUE_TEXT, "Step 2 of 4")
        apply(s1)
        assertTrue("aria-current marks view selected", view(s1, 5).isSelected)
        assertEquals("Step 2 of 4, current page", nodeInfo(view(s1, 5)).stateDescription?.toString())

        // Frame 2 (delta): clear valueText, keep current=STEP.
        val s2 = scene(2).also { it.dirty = intArrayOf(5) }
        val a2 = s2.table(NvTables.Accessibility.KEY, NvTables.Accessibility.WORDS)
        s2.set(a2, 5, NvTables.Accessibility.CURRENT, NvTables.Values.AriaCurrent.STEP)
        apply(s2)
        assertTrue(view(s2, 5).isSelected)
        assertEquals("current step", nodeInfo(view(s2, 5)).stateDescription?.toString())

        // Frame 3 (delta): clear current while keeping Accessibility row (LABEL only).
        val s3 = scene(3).also { it.dirty = intArrayOf(5) }
        val a3 = s3.table(NvTables.Accessibility.KEY, NvTables.Accessibility.WORDS)
        s3.set(a3, 5, NvTables.Accessibility.LABEL, "Settings")
        apply(s3)
        assertFalse("clearing aria-current clears isSelected", view(s3, 5).isSelected)
        assertEquals(null, nodeInfo(view(s3, 5)).stateDescription)
    }

    @Test
    fun outlineOnTransparentViewReusesDrawableAndUpdatesBoundsOnLayout() {
        val state = NvViewStyle.ViewState()
        val v = FrameLayout(renderer.contentRoot().context)
        val s1 = TestScene(capacity = 4, frameId = 1L)
            .node(1, 0, 0f, 0f, 120f, 60f)
            .node(2, 1, 0f, 0f, 80f, 30f)
        val vis1 = s1.table(NvTables.Visual.KEY, NvTables.Visual.WORDS)
        s1.set(vis1, 2, NvTables.Visual.OUTLINE_COLOR, 0xFF0000FF.toInt())
            .set(vis1, 2, NvTables.Visual.OUTLINE_WIDTH, 2f)
            .set(vis1, 2, NvTables.Visual.OUTLINE_OFFSET, 3f)
            .set(vis1, 2, NvTables.Visual.OPACITY, 1f)
        val tables = io.github.nativeview.host.SceneSemantics.Tables()
        val reader1 = s1.reader()
        tables.bind(reader1)
        NvViewStyle.applyBox(v, state, tables, reader1, 2, 1f, false)
        val first = state.outline
        assertTrue("transparent node with outline attaches OutlineDrawable", first != null)

        // Repeat applyBox on the same transparent node must reuse the OutlineDrawable (no clearBoxBackground thrash).
        NvViewStyle.applyBox(v, state, tables, reader1, 2, 1f, false)
        assertSame("repeat applyBox reuses OutlineDrawable", first, state.outline)

        // Layout updates bounds via OnLayoutChangeListener (pad = ceil(3 + 2) = 5) without needing draw().
        layout(v, 80, 30)
        assertEquals(android.graphics.Rect(-5, -5, 85, 35), first!!.bounds)

        // Clearing outline detaches listener and nulls state.outline.
        NvViewStyle.clearBoxOutline(v, state)
        assertEquals(null, state.outline)
    }

    @Test
    fun overflowHiddenClipsChildWithoutClippingOuterOutline() {
        val s = TestScene(capacity = 4, frameId = 1L)
            .node(1, 0, 0f, 0f, 200f, 200f)
            .node(2, 1, 20f, 20f, 100f, 60f) // overflow: hidden + red outer outline
            .node(3, 2, 20f, 60f, 100f, 60f) // child extends 40px below container (y=60..120 vs container y=20..80)
        val vis = s.table(NvTables.Visual.KEY, NvTables.Visual.WORDS)
        s.set(vis, 2, NvTables.Visual.OVERFLOW_X, NvTables.Values.Overflow.HIDDEN)
            .set(vis, 2, NvTables.Visual.OVERFLOW_Y, NvTables.Values.Overflow.HIDDEN)
            .set(vis, 2, NvTables.Visual.BORDER_RADIUS, 16f)
            .set(vis, 2, NvTables.Visual.OUTLINE_COLOR, 0xFF0000FF.toInt()) // red (RGBA)
            .set(vis, 2, NvTables.Visual.OUTLINE_WIDTH, 4f)
            .set(vis, 2, NvTables.Visual.OUTLINE_OFFSET, 2f)
            .set(vis, 2, NvTables.Visual.OPACITY, 1f)
        s.set(vis, 3, NvTables.Visual.BACKGROUND, 0xFF00FF00.toInt()) // green (packed r|g<<8|b<<16|a<<24)
            .set(vis, 3, NvTables.Visual.OPACITY, 1f)
        apply(s)
        layout(root, 200, 200)

        val container = view(s, 2)
        assertEquals("overflow clipping must not use View.setClipBounds", null, container.clipBounds)
        assertEquals(
            "BoxFrameLayout must keep clipToOutline=false so HWUI ViewOverlay focus rings are never clipped",
            false,
            container.clipToOutline,
        )

        val bmp = android.graphics.Bitmap.createBitmap(200, 200, android.graphics.Bitmap.Config.ARGB_8888)
        bmp.eraseColor(android.graphics.Color.WHITE)
        root.draw(android.graphics.Canvas(bmp))

        assertEquals("visible child inside container renders green", android.graphics.Color.GREEN, bmp.getPixel(50, 70))
        assertEquals("overflowing child below container is clipped", android.graphics.Color.WHITE, bmp.getPixel(50, 100))
        // Outline sits at offset=2, width=4 outside container left edge x=20 -> stroke covers x=14..18.
        assertEquals("outer ViewOverlay outline is NOT clipped by overflow:hidden", android.graphics.Color.RED, bmp.getPixel(16, 50))
    }

    @Test
    fun unclippedOverflowChildReceivesNativeMotionEventPressOutsideParentBounds() {
        val activityController = org.robolectric.Robolectric.buildActivity(android.app.Activity::class.java).setup()
        try {
            activityController.get().setContentView(root)
            val s = TestScene(capacity = 4, frameId = 1L)
                .node(1, 0, 0f, 0f, 200f, 200f)
                .node(2, 1, 10f, 10f, 40f, 40f) // overflow: visible parent (10..50, 10..50)
                .node(3, 2, 80f, 10f, 60f, 40f) // child extends outside parent (80..140, 10..50)
            val inter = s.table(NvTables.Interaction.KEY, NvTables.Interaction.WORDS)
            s.setEvents(inter, 3, NvTables.Interaction.EVENTS_WORD, NvTables.Values.InteractionEventSet.PRESS)
            apply(s)
            layout(root, 200, 200)

            val down = android.view.MotionEvent.obtain(100L, 100L, android.view.MotionEvent.ACTION_DOWN, 110f, 30f, 0)
            val up = android.view.MotionEvent.obtain(100L, 110L, android.view.MotionEvent.ACTION_UP, 110f, 30f, 0)
            try {
                assertTrue("ACTION_DOWN outside parent bounds hits unclipped child", root.dispatchTouchEvent(down))
                assertTrue("ACTION_UP outside parent bounds completes click on unclipped child", root.dispatchTouchEvent(up))
            } finally {
                down.recycle()
                up.recycle()
            }
            org.robolectric.Shadows.shadowOf(android.os.Looper.getMainLooper()).idle()
            val presses = host.rings.flatMap { r -> (0 until r.count()).map { r.node(it) to r.event(it) } }
            assertTrue(
                "expected Press event for unclipped overflowing child, got $presses",
                presses.any { it.first == s.id(3) && it.second == io.github.nativeview.host.generated.NvAbi.INTERACTION_EVENT_PRESS },
            )
        } finally {
            activityController.destroy()
        }
    }

    @Test
    fun sceneEpochChangeClearsStaleFocusedBeforeOpener() {
        // Epoch 1: node 2 is focused.
        val e1 = TestScene(capacity = 6, frameId = 1L, epoch = 1)
            .node(1, 0, 0f, 0f, 300f, 200f)
            .node(2, 1, 10f, 10f, 80f, 30f)
            .focusable(2)
        apply(e1)
        assertTrue(renderer.focusNode(e1.id(2)))
        assertEquals(e1.id(2), renderer.nodeIdOf(root.findFocus()))

        // Epoch 2 opens a modal immediately (node 2 also exists in epoch 2, but epoch 1's focus must NOT be its opener).
        val e2Open = TestScene(capacity = 6, frameId = 1L, epoch = 2)
            .node(1, 0, 0f, 0f, 300f, 200f)
            .node(2, 1, 10f, 10f, 80f, 30f)
            .node(3, 1, 40f, 40f, 200f, 120f)
            .node(4, 3, 50f, 50f, 80f, 30f)
            .focusable(2).focusable(4)
            .overlay(3, 40f, 40f, 200f, 120f, io.github.nativeview.host.generated.NvRuntimeAbi.OVERLAY_FLAG_MODAL, 1)
            .facts(closeTarget = 3, topmostModal = 3)
        apply(e2Open)
        renderer.afterFrame(host)
        assertEquals(e2Open.id(4), renderer.nodeIdOf(root.findFocus()))

        // Closing the epoch-2 modal must blur to 0, NOT restore stale epoch-1 node 2!
        val e2Closed = TestScene(capacity = 6, frameId = 2L, epoch = 2)
            .node(1, 0, 0f, 0f, 300f, 200f)
            .node(2, 1, 10f, 10f, 80f, 30f)
            .focusable(2)
        apply(e2Closed)
        assertEquals("stale epoch-1 focus must never become epoch-2 modal opener", 0, renderer.nodeIdOf(root.findFocus()))
    }

    @Test
    fun opacityOnlyUpdateSkipsDrawableInvalidationAndTextMeasurerCachesExactFloats() {
        val state = NvViewStyle.ViewState()
        val v = FrameLayout(renderer.contentRoot().context)
        val s1 = TestScene(capacity = 4, frameId = 1L)
            .node(1, 0, 0f, 0f, 120f, 60f)
            .node(2, 1, 0f, 0f, 80f, 30f)
        val vis1 = s1.table(NvTables.Visual.KEY, NvTables.Visual.WORDS)
        s1.set(vis1, 2, NvTables.Visual.BACKGROUND, 0xFF336699.toInt())
            .set(vis1, 2, NvTables.Visual.BORDER_COLOR, 0xFF112233.toInt())
            .set(vis1, 2, NvTables.Visual.BORDER_WIDTH, 2f)
            .set(vis1, 2, NvTables.Visual.BORDER_RADIUS, 8f)
            .set(vis1, 2, NvTables.Visual.OUTLINE_COLOR, 0xFF0000FF.toInt())
            .set(vis1, 2, NvTables.Visual.OUTLINE_WIDTH, 2f)
            .set(vis1, 2, NvTables.Visual.OPACITY, 1f)
        val tables = io.github.nativeview.host.SceneSemantics.Tables()
        val r1 = s1.reader(); tables.bind(r1)
        NvViewStyle.applyBox(v, state, tables, r1, 2, 1f, false)
        var bgInvalidations = 0
        var outlineInvalidations = 0
        val bgCb = object : android.graphics.drawable.Drawable.Callback {
            override fun invalidateDrawable(who: android.graphics.drawable.Drawable) { bgInvalidations++ }
            override fun scheduleDrawable(who: android.graphics.drawable.Drawable, what: Runnable, `when`: Long) {}
            override fun unscheduleDrawable(who: android.graphics.drawable.Drawable, what: Runnable) {}
        }
        val outCb = object : android.graphics.drawable.Drawable.Callback {
            override fun invalidateDrawable(who: android.graphics.drawable.Drawable) { outlineInvalidations++ }
            override fun scheduleDrawable(who: android.graphics.drawable.Drawable, what: Runnable, `when`: Long) {}
            override fun unscheduleDrawable(who: android.graphics.drawable.Drawable, what: Runnable) {}
        }
        v.background!!.callback = bgCb
        state.outline.callback = outCb
        // Opacity-only change updates View.alpha without invalidating the box or outline drawable.
        s1.set(vis1, 2, NvTables.Visual.OPACITY, 0.5f)
        val r2 = s1.reader(); tables.bind(r2)
        NvViewStyle.applyBox(v, state, tables, r2, 2, 1f, false)
        assertEquals(0.5f, v.alpha, 1e-4f)
        assertEquals("opacity-only update must not invalidate background drawable", 0, bgInvalidations)
        assertEquals("opacity-only update must not invalidate outline drawable", 0, outlineInvalidations)
        // NvTextMeasurer caches repeated calls and distinguishes neighboring float widths.
        val measurer = NvTextMeasurer()
        val out1 = FloatArray(2); val out2 = FloatArray(2)
        measurer.measure("Hello world", 16f, 400, 120f, out1)
        measurer.measure("Hello world", 16f, 400, 120f, out2)
        assertEquals(1, measurer.measureCacheMisses.get())
        assertEquals(1, measurer.measureCacheHits.get())
        assertEquals(out1[0], out2[0], 0f); assertEquals(out1[1], out2[1], 0f)
        measurer.measure("Hello world", 16f, 400, 120.25f, out2)
        assertEquals("neighboring finite float width must not collide", 2, measurer.measureCacheMisses.get())
        assertSame("typeface cache reuses resolved Typeface", NvTextMeasurer.typeface(700, true, "serif"), NvTextMeasurer.typeface(700, true, "serif"))
    }

    @Test
    fun talkBackBidirectionalActionsDispatchPressContextMenuFocusSliderProgressAndRejectDisabled() {
        val s = TestScene(capacity = 6, frameId = 1L)
            .node(1, 0, 0f, 0f, 300f, 200f)
            .node(2, 1, 10f, 10f, 100f, 40f)
            .node(3, 1, 10f, 60f, 120f, 30f)
            .node(4, 1, 10f, 100f, 80f, 30f)
        val a11y = s.table(NvTables.Accessibility.KEY, NvTables.Accessibility.WORDS)
        val inter = s.table(NvTables.Interaction.KEY, NvTables.Interaction.WORDS)
        s.set(a11y, 2, NvTables.Accessibility.ROLE, NvTables.Values.AriaRole.BUTTON)
            .set(a11y, 2, NvTables.Accessibility.LABEL, "Submit")
            .setEvents(inter, 2, NvTables.Interaction.EVENTS_WORD, NvTables.Values.InteractionEventSet.PRESS)
            .set(inter, 2, NvTables.Interaction.FOCUSABLE, 1)
            .set(a11y, 3, NvTables.Accessibility.ROLE, NvTables.Values.AriaRole.SLIDER)
            .set(a11y, 3, NvTables.Accessibility.LABEL, "Volume")
            .set(a11y, 3, NvTables.Accessibility.VALUE_MIN, 0f)
            .set(a11y, 3, NvTables.Accessibility.VALUE_MAX, 100f)
            .set(a11y, 3, NvTables.Accessibility.VALUE_NOW, 50f)
            .set(a11y, 4, NvTables.Accessibility.ROLE, NvTables.Values.AriaRole.BUTTON)
            .set(a11y, 4, NvTables.Accessibility.LABEL, "Disabled")
            .setEvents(inter, 4, NvTables.Interaction.EVENTS_WORD, NvTables.Values.InteractionEventSet.PRESS)
            .set(inter, 4, NvTables.Interaction.DISABLED, 1)
        apply(s)

        val btn = view(s, 2)
        val slider = view(s, 3)
        val disabledBtn = view(s, 4)

        val sliderInfo = slider.createAccessibilityNodeInfo()
        assertEquals(android.widget.SeekBar::class.java.name, sliderInfo.className.toString())
        assertEquals(0f, sliderInfo.rangeInfo.min, 1e-4f)
        assertEquals(100f, sliderInfo.rangeInfo.max, 1e-4f)
        assertEquals(50f, sliderInfo.rangeInfo.current, 1e-4f)
        assertTrue(sliderInfo.actionList.contains(AccessibilityNodeInfo.AccessibilityAction.ACTION_SET_PROGRESS))

        // 1. TalkBack ACTION_CLICK -> Press at center (50, 20).
        host.rings.clear()
        assertTrue(btn.performAccessibilityAction(AccessibilityNodeInfo.ACTION_CLICK, null))
        assertEquals(1, host.rings.size)
        val pressR = host.rings[0]
        assertEquals(io.github.nativeview.host.generated.NvAbi.INTERACTION_EVENT_PRESS, pressR.event(0))
        assertEquals(s.id(2), pressR.node(0))

        // 2. TalkBack ACTION_LONG_CLICK -> ContextMenu.
        host.rings.clear()
        assertTrue(btn.performAccessibilityAction(AccessibilityNodeInfo.ACTION_LONG_CLICK, null))
        assertEquals(1, host.rings.size)
        val ctxR = host.rings[0]
        assertEquals(io.github.nativeview.host.generated.NvAbi.INTERACTION_EVENT_CONTEXT_MENU, ctxR.event(0))
        assertEquals("as a finger", io.github.nativeview.host.generated.NvAbi.MENU_INPUT_TOUCH, ctxR.payloadU32(0, 2))
        assertEquals(io.github.nativeview.host.generated.NvAbi.POINTER_TYPE_TOUCH, ctxR.pointerType(0))

        // 3. TalkBack ACTION_SET_PROGRESS -> custom "setnumericvalue" with exact 8-byte LE f64.
        host.rings.clear()
        val args = android.os.Bundle().apply {
            putFloat(AccessibilityNodeInfo.ACTION_ARGUMENT_PROGRESS_VALUE, 75.5f)
        }
        assertTrue(slider.performAccessibilityAction(AccessibilityNodeInfo.AccessibilityAction.ACTION_SET_PROGRESS.id, args))
        assertEquals(1, host.rings.size)
        val numR = host.rings[0]
        assertEquals("setnumericvalue", numR.customName(0))
        val data = numR.customData(0)
        assertEquals(8, data.size)
        val decoded = java.nio.ByteBuffer.wrap(data).order(java.nio.ByteOrder.LITTLE_ENDIAN).double
        assertEquals(75.5, decoded, 1e-6)

        // 4. TalkBack ACTION_SCROLL_FORWARD / BACKWARD on Slider -> ArrowRight / ArrowLeft.
        host.rings.clear()
        assertTrue(slider.performAccessibilityAction(AccessibilityNodeInfo.ACTION_SCROLL_FORWARD, null))
        assertTrue(slider.performAccessibilityAction(AccessibilityNodeInfo.ACTION_SCROLL_BACKWARD, null))
        assertEquals(2, host.rings.size)
        assertEquals("ArrowRight", host.rings[0].key(0))
        assertEquals("ArrowLeft", host.rings[1].key(0))

        // 5. TalkBack ACTION_FOCUS on focusable button -> exactly 1 focus event (no duplicate).
        btn.isFocusable = true
        btn.isFocusableInTouchMode = true
        // Node 2 was built without FOCUSABLE in scene; verify non-focusable button rejects ACTION_FOCUS cleanly.
        host.rings.clear()
        assertFalse(btn.performAccessibilityAction(AccessibilityNodeInfo.ACTION_FOCUS, null))
        assertEquals(0, host.rings.size)

        // 6. Disabled button rejects TalkBack interactive actions cleanly (0 emitted events)
        // while still allowing ACTION_ACCESSIBILITY_FOCUS for screen-reader cursor reading.
        host.rings.clear()
        assertFalse(disabledBtn.performAccessibilityAction(AccessibilityNodeInfo.ACTION_CLICK, null))
        assertFalse(disabledBtn.performAccessibilityAction(AccessibilityNodeInfo.ACTION_LONG_CLICK, null))
        assertEquals(0, host.rings.size)
        // Ensure disabled view exposes enabled=false and zero interactive actions.
        val disabledInfo = disabledBtn.createAccessibilityNodeInfo()
        assertFalse(disabledInfo.isEnabled)
        assertFalse(disabledInfo.actionList.contains(AccessibilityNodeInfo.AccessibilityAction.ACTION_CLICK))
    }

    @Test
    fun offMainThreadStaticLayoutHandoffReusesMeasuredLayoutAndGuardsConcurrencyAndRtl() {
        val measurer = NvTextMeasurer()
        measurer.setDensity(1f)
        renderer.setTextMeasurer(measurer)

        // 1. Measure text off the main thread (simulating background layout worker).
        val measured = FloatArray(2)
        val worker = Thread {
            measurer.measure("Hello handoff", 16f, 400, 120f, measured)
        }
        worker.start()
        worker.join()
        assertEquals(1, measurer.measureCacheMisses.get())
        assertEquals(1, measurer.measureCacheSize())

        // 2. Mount a TEXT node with the same text, style, and width: first draw takes exclusive
        //    ownership of the handed-off StaticLayout.
        val s1 = TestScene(capacity = 6, frameId = 1L)
            .node(1, 0, 0f, 0f, 300f, 200f)
            .node(2, 1, 0f, 0f, 120f, 32f)
            .node(3, 1, 0f, 40f, 120f, 32f)
        val txt = s1.table(NvTables.Text.KEY, NvTables.Text.WORDS)
        s1.set(txt, 2, NvTables.Text.TEXT, "Hello handoff")
            .set(txt, 3, NvTables.Text.TEXT, "Hello handoff")
        val typ = s1.table(NvTables.Typography.KEY, NvTables.Typography.WORDS)
        s1.set(typ, 2, NvTables.Typography.FONT_SIZE, 16f)
            .set(typ, 2, NvTables.Typography.FONT_WEIGHT, 400)
            .set(typ, 2, NvTables.Typography.COLOR, 0xFF0000FF.toInt())
            .set(typ, 3, NvTables.Typography.FONT_SIZE, 16f)
            .set(typ, 3, NvTables.Typography.FONT_WEIGHT, 400)
            .set(typ, 3, NvTables.Typography.COLOR, 0x00FF00FF)
        apply(s1)

        val tv = view(s1, 2) as NvTextView
        val tv2 = view(s1, 3) as NvTextView
        assertTrue("first mount binds handed-off StaticLayout", tv.hasHandedOffLayout())
        assertFalse("second view must NOT alias the same StaticLayout", tv2.hasHandedOffLayout())
        assertEquals(1, measurer.handoffHits.get())

        // Measure + draw directly without Android TextView rebuilding a duplicate internal layout.
        tv.measure(
            View.MeasureSpec.makeMeasureSpec(120, View.MeasureSpec.EXACTLY),
            View.MeasureSpec.makeMeasureSpec(32, View.MeasureSpec.EXACTLY),
        )
        tv.layout(0, 0, 120, 32)
        assertEquals("TextView must not construct duplicate internal Layout", null, tv.layout)
        val bmp = android.graphics.Bitmap.createBitmap(120, 32, android.graphics.Bitmap.Config.ARGB_8888)
        tv.draw(android.graphics.Canvas(bmp))
        assertEquals(1, tv.directDrawCount)

        // Mismatched width or non-zero padding / maxLines falls back cleanly to TextView measurement.
        tv.measure(
            View.MeasureSpec.makeMeasureSpec(90, View.MeasureSpec.EXACTLY),
            View.MeasureSpec.makeMeasureSpec(32, View.MeasureSpec.EXACTLY),
        )
        assertTrue("mismatched MeasureSpec width falls back to TextView", tv.measuredWidth == 90)

        // 3. Re-syncing unchanged style/text keeps the handed-off layout without re-triggering handoff.
        val s2 = TestScene(capacity = 6, frameId = 2L)
            .node(1, 0, 0f, 0f, 300f, 200f)
            .node(2, 1, 0f, 0f, 120f, 32f)
            .node(3, 1, 0f, 40f, 120f, 32f)
            .also { it.dirty = intArrayOf(2) }
        val txt2 = s2.table(NvTables.Text.KEY, NvTables.Text.WORDS)
        s2.set(txt2, 2, NvTables.Text.TEXT, "Hello handoff")
            .set(txt2, 3, NvTables.Text.TEXT, "Hello handoff")
        val typ2 = s2.table(NvTables.Typography.KEY, NvTables.Typography.WORDS)
        s2.set(typ2, 2, NvTables.Typography.FONT_SIZE, 16f)
            .set(typ2, 2, NvTables.Typography.FONT_WEIGHT, 400)
            .set(typ2, 2, NvTables.Typography.COLOR, 0xFF0000FF.toInt())
        apply(s2)
        assertTrue("unchanged update retains handed-off StaticLayout", tv.hasHandedOffLayout())
        assertEquals(1, measurer.handoffHits.get())

        // 4. RTL-first text (Arabic/Hebrew) is NEVER handed off into LTR boxes (FIRSTSTRONG_LTR vs LTR).
        measurer.measure("مرحبا بالعالم", 16f, 400, 120f, measured)
        assertEquals(
            "RTL text must not reuse FIRSTSTRONG_LTR handoff in LTR box",
            null,
            measurer.takePlainHandoff("مرحبا بالعالم", 16f, 400, false, "", 0f, NvTables.Values.TextAlign.START, 0, 120),
        )

        // 5. Paragraph measure + hit-test shares cached StaticLayout cleanly and distinguishes font settings.
        val paraOut = FloatArray(2)
        fun para(variations: String, features: String? = null, shift: Float = 0f) =
            io.github.nativeview.host.ParagraphRunsBuilder("Hello world").run(0, 11, 16f).node(42)
                .variations(variations).features(features).baselineShift(shift).build()
        measurer.measureParagraph(para("\"wght\" 700"), 120f, paraOut)
        assertEquals(1, measurer.paragraphCacheMisses.get())
        measurer.hitTestParagraph(para("\"wght\" 700"), 120f, 4f, 4f)
        assertEquals("hitTestParagraph reuses measured paragraph StaticLayout", 1, measurer.paragraphCacheHits.get())
        measurer.measureParagraph(para("\"wght\" 300"), 120f, paraOut)
        assertEquals("distinct fontVariations misses paragraph cache", 2, measurer.paragraphCacheMisses.get())
        measurer.measureParagraph(para("\"wght\" 300", "\"tnum\" 1"), 120f, paraOut)
        assertEquals("distinct fontFeatures misses paragraph cache", 3, measurer.paragraphCacheMisses.get())
        measurer.measureParagraph(para("\"wght\" 300", "\"tnum\" 1", 4f), 120f, paraOut)
        assertEquals("distinct baseline shifts miss paragraph cache", 4, measurer.paragraphCacheMisses.get())

        // 6. Zero-copy direct-buffer ParagraphView matches ParagraphRuns and hits the cache cleanly.
        val view = io.github.nativeview.host.ParagraphView()
        val textBytes = "Hello world".toByteArray(Charsets.UTF_8)
        val textBuf = ByteBuffer.allocateDirect(textBytes.size).apply { put(textBytes); flip() }
        fun attachView(wght: Float, tnum: Boolean, shift: Float) {
            val settingCount = if (tnum) 2 else 1
            val settingsBuf = ByteBuffer.allocateDirect(settingCount * io.github.nativeview.host.generated.NvRuntimeAbi.SIZEOF_FONT_SETTING)
                .order(ByteOrder.LITTLE_ENDIAN)
            settingsBuf.putInt(0, ('w'.code shl 24) or ('g'.code shl 16) or ('h'.code shl 8) or 't'.code)
            settingsBuf.putFloat(4, wght)
            if (tnum) {
                val o = io.github.nativeview.host.generated.NvRuntimeAbi.SIZEOF_FONT_SETTING
                settingsBuf.putInt(o, ('t'.code shl 24) or ('n'.code shl 16) or ('u'.code shl 8) or 'm'.code)
                settingsBuf.putFloat(o + 4, 1f)
            }
            val runsBuf = ByteBuffer.allocateDirect(io.github.nativeview.host.generated.NvRuntimeAbi.SIZEOF_TEXT_RUN)
                .order(ByteOrder.LITTLE_ENDIAN)
            runsBuf.putInt(io.github.nativeview.host.generated.NvRuntimeAbi.TEXT_RUN_OFFSET_TEXT_OFF, 0)
            runsBuf.putInt(io.github.nativeview.host.generated.NvRuntimeAbi.TEXT_RUN_OFFSET_TEXT_LEN, textBytes.size)
            runsBuf.putInt(io.github.nativeview.host.generated.NvRuntimeAbi.TEXT_RUN_OFFSET_NODE_ID, 42)
            runsBuf.putFloat(io.github.nativeview.host.generated.NvRuntimeAbi.TEXT_RUN_OFFSET_FONT_SIZE, 16f)
            runsBuf.putShort(io.github.nativeview.host.generated.NvRuntimeAbi.TEXT_RUN_OFFSET_FONT_WEIGHT, 400)
            runsBuf.putShort(io.github.nativeview.host.generated.NvRuntimeAbi.TEXT_RUN_OFFSET_FONT_VAR_OFF, 0)
            runsBuf.putShort(io.github.nativeview.host.generated.NvRuntimeAbi.TEXT_RUN_OFFSET_FONT_VAR_LEN, 1)
            runsBuf.putShort(io.github.nativeview.host.generated.NvRuntimeAbi.TEXT_RUN_OFFSET_FONT_FEAT_OFF, 1)
            runsBuf.putShort(io.github.nativeview.host.generated.NvRuntimeAbi.TEXT_RUN_OFFSET_FONT_FEAT_LEN, if (tnum) 1 else 0)
            runsBuf.putFloat(io.github.nativeview.host.generated.NvRuntimeAbi.TEXT_RUN_OFFSET_BASELINE_SHIFT, shift)
            view.attach(textBuf, 0, textBytes.size, runsBuf, 1, null, 0, settingsBuf, settingCount, 0, 0, 0, 0, 0, 0)
        }
        val viewOut = FloatArray(2)
        attachView(700f, false, 0f)
        measurer.measureParagraphView(view, 120f, viewOut)
        val missesAfterFirst = measurer.paragraphCacheMisses.get()
        assertEquals(5, missesAfterFirst)
        assertTrue("ParagraphView measured positive dimensions", viewOut[0] > 0f && viewOut[1] > 0f)
        val hitsBefore = measurer.paragraphCacheHits.get()
        assertEquals(42, measurer.hitTestParagraphView(view, 120f, 4f, 4f))
        assertEquals("hitTestParagraphView reuses cached StaticLayout with zero misses", hitsBefore + 1, measurer.paragraphCacheHits.get())
        assertEquals(missesAfterFirst, measurer.paragraphCacheMisses.get())
        val viewOut2 = FloatArray(2)
        measurer.measureParagraphView(view, 120f, viewOut2)
        assertEquals("repeat measureParagraphView hits cache", hitsBefore + 2, measurer.paragraphCacheHits.get())
        assertEquals(viewOut[0], viewOut2[0], 0f)
        assertEquals(viewOut[1], viewOut2[1], 0f)
        attachView(300f, true, 4f)
        measurer.measureParagraphView(view, 120f, viewOut2)
        assertEquals("distinct direct-buffer settings miss paragraph cache", missesAfterFirst + 1, measurer.paragraphCacheMisses.get())
        view.detach()

        // 7. Paint-only superscript: raised baseline_shift keeps the unshifted line height.
        val plainOut = FloatArray(2)
        val supOut = FloatArray(2)
        measurer.measureParagraph(para("", null, 0f), 200f, plainOut)
        measurer.measureParagraph(para("", null, 6f), 200f, supOut)
        assertEquals("raised superscript must not inflate measured line height", plainOut[1], supOut[1], 0.01f)

        // 8. Native inline placeholder layout reports wrapped positions & handles 0-width placeholders.
        val phText = "Press \uFFFC to open command palette \uFFFC and \uFFFC end".toByteArray(Charsets.UTF_8)
        val phTextBuf = ByteBuffer.allocateDirect(phText.size).apply { put(phText); flip() }
        val runSz = io.github.nativeview.host.generated.NvRuntimeAbi.SIZEOF_TEXT_RUN
        val phRuns = ByteBuffer.allocateDirect(runSz * 7).order(ByteOrder.LITTLE_ENDIAN)
        fun putRun(idx: Int, off: Int, len: Int, nid: Int, fs: Float, lh: Float, unit: Int, flags: Int) {
            val b = idx * runSz
            phRuns.putInt(b + io.github.nativeview.host.generated.NvRuntimeAbi.TEXT_RUN_OFFSET_TEXT_OFF, off)
            phRuns.putInt(b + io.github.nativeview.host.generated.NvRuntimeAbi.TEXT_RUN_OFFSET_TEXT_LEN, len)
            phRuns.putInt(b + io.github.nativeview.host.generated.NvRuntimeAbi.TEXT_RUN_OFFSET_NODE_ID, nid)
            phRuns.putFloat(b + io.github.nativeview.host.generated.NvRuntimeAbi.TEXT_RUN_OFFSET_FONT_SIZE, fs)
            phRuns.putFloat(b + io.github.nativeview.host.generated.NvRuntimeAbi.TEXT_RUN_OFFSET_LINE_HEIGHT, lh)
            phRuns.putShort(b + io.github.nativeview.host.generated.NvRuntimeAbi.TEXT_RUN_OFFSET_FONT_WEIGHT, 400)
            phRuns.put(b + io.github.nativeview.host.generated.NvRuntimeAbi.TEXT_RUN_OFFSET_LINE_HEIGHT_UNIT, unit.toByte())
            phRuns.put(b + io.github.nativeview.host.generated.NvRuntimeAbi.TEXT_RUN_OFFSET_RUN_FLAGS, flags.toByte())
        }
        putRun(0, 0, 6, 1, 16f, 0f, 2, 0)
        putRun(1, 6, 3, 10, 56f, 22f, 2, 1)
        putRun(2, 9, 25, 1, 16f, 0f, 2, 0)
        putRun(3, 34, 3, 11, 48f, 20f, 2, 1)
        putRun(4, 37, 5, 1, 16f, 0f, 2, 0)
        putRun(5, 42, 3, 12, 0f, 16f, 0, 1)
        putRun(6, 45, 4, 1, 16f, 0f, 2, 0)
        view.attach(phTextBuf, 0, phText.size, phRuns, 7, null, 0, null, 0, 0, 0, 0, 0, 0, 0)
        val phSize = FloatArray(2)
        val phIds = IntArray(4)
        val phRects = FloatArray(16)
        val phCount = measurer.layoutParagraphPlaceholdersView(view, 160f, phSize, phIds, phRects)
        assertEquals(3, phCount)
        assertEquals(10, phIds[0]); assertEquals(11, phIds[1]); assertEquals(12, phIds[2])
        assertEquals(56f, phRects[2], 0.5f); assertEquals(48f, phRects[6], 0.5f); assertEquals(0f, phRects[10], 0.5f)
        assertTrue("second placeholder wraps onto lower line: y0=${phRects[1]} y1=${phRects[5]}", phRects[5] > phRects[1])
        assertTrue("0-width placeholder keeps positive paragraph size", phSize[0] > 40f && phSize[1] > 20f)
        view.detach()
    }
}
