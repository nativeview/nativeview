package dev.nve.android

import android.graphics.Bitmap
import android.graphics.Canvas as AndroidCanvas
import android.graphics.Color as AndroidColor
import android.view.InputDevice
import android.view.MotionEvent
import android.view.View
import android.view.ViewGroup
import android.view.accessibility.AccessibilityNodeInfo
import android.widget.EditText
import android.widget.FrameLayout
import android.widget.HorizontalScrollView
import android.widget.ScrollView
import android.widget.TextView
import dev.nve.compose.TestScene
import dev.nve.compose.imageSourceBytes
import dev.nve.host.DrawList
import dev.nve.host.ImageSource
import dev.nve.host.generated.NveAbi
import dev.nve.host.generated.NveModuleTables
import dev.nve.host.generated.NveTables
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotSame
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test
import org.robolectric.annotation.Config
import java.nio.ByteBuffer
import java.nio.ByteOrder

/** `NveSceneRenderer` frame reconciliation, the top-layer portal, scrolling and resources on real Android Views (Robolectric). */
class NveSceneRendererTest : RendererTestBase() {
    @Test
    fun aChainedFrameTouchesOnlyItsDirtyMovedAndRemovedNodes() {
        val first = scene(1)
        apply(first)
        val label = view(first, 5) as TextView
        assertEquals("Label", label.text.toString())
        label.text = "tampered"  // only a re-apply of node 5 could restore it

        val next = scene(2).also {
            it.set(it.table(NveTables.Text.KEY, NveTables.Text.WORDS), 3, NveTables.Text.TEXT, "Edited")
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

    @Test
    fun aNewSceneEpochDropsEveryViewAndItsState() {
        val first = scene(1, epoch = 0)
        apply(first)
        val edit = view(first, 4) as EditText
        val scroller = view(first, 6)
        apply(scene(2, epoch = 1))
        val again = scene(2, epoch = 1)
        assertNotSame("same id, new epoch: a fresh view", edit, view(again, 4))
        assertNotSame(scroller, view(again, 6))
        assertTrue("old views left the tree", edit.parent == null && scroller.parent == null)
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
            .also { it.set(it.table(NveTables.Overlay.KEY, NveTables.Overlay.WORDS), 4, NveTables.Overlay.OPTIONS, 0) }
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

        val modalFlags = dev.nve.host.generated.NveRuntimeAbi.OVERLAY_FLAG_MODAL or
            dev.nve.host.generated.NveRuntimeAbi.OVERLAY_FLAG_BACKDROP_SCRIM or
            dev.nve.host.generated.NveRuntimeAbi.OVERLAY_FLAG_LIGHT_DISMISS
        val opened = tree(2L).overlay(4, 40f, 60f, 200f, 120f, modalFlags, 1).facts(closeTarget = 4, topmostModal = 4)
        opened.set(opened.table(NveTables.Overlay.KEY, NveTables.Overlay.WORDS), 4, NveTables.Overlay.OPTIONS, 1 or 2 or 4 or 64)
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
        assertEquals(dev.nve.host.generated.NveAbi.TABLE_CUSTOM, r.table(0))
        assertEquals("close", r.customName(0))
        assertEquals(opened.id(4), r.node(0))
        assertTrue((r.flags(0) and dev.nve.host.generated.NveAbi.EVENT_FLAG_NO_BUBBLE) != 0)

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
            .also { it.set(it.table(NveTables.Overlay.KEY, NveTables.Overlay.WORDS), 4, NveTables.Overlay.OPTIONS, 1) }
            .also { if (cardHidden) it.boxKind(2, dev.nve.host.generated.NveRuntimeAbi.BOX_KIND_NONE) else it.overlay(4, 40f, 60f, 200f, 120f) }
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
        apply(scene(1, axes = NveTables.Values.ScrollAxes.VERTICAL))
        val s = scene(2, axes = NveTables.Values.ScrollAxes.HORIZONTAL).also { it.dirty = intArrayOf(6) }
        assertTrue(renderer.viewOf(s.id(6)) is ScrollView)
        apply(s)
        val horizontal = renderer.viewOf(s.id(6))
        assertTrue("vertical -> horizontal recreates the view", horizontal is HorizontalScrollView)
        assertSame("the recreated view sits in its parent", (view(s, 2) as FrameLayout), horizontal!!.parent)
        assertEquals("children follow the new content", 1, ((horizontal as HorizontalScrollView).getChildAt(0) as FrameLayout).childCount)

        apply(scene(3, axes = NveTables.Values.ScrollAxes.BOTH).also { it.dirty = intArrayOf(6) })
        val both = renderer.viewOf(s.id(6)) as ScrollView
        assertTrue("both axes: horizontal scroller inside a vertical one", both.getChildAt(0) is HorizontalScrollView)

        apply(scene(4, axes = NveTables.Values.ScrollAxes.NONE).also { it.dirty = intArrayOf(6) })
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

        val none = scene(2, axes = NveTables.Values.ScrollAxes.NONE).scroll(6, 0f, 30f).also { it.dirty = intArrayOf(6) }
        apply(none)
        val frame = view(none, 6)
        layout(frame, 200, 80)
        assertEquals("NONE is a clipping frame the runtime still scrolls", 30, frame.scrollY)
    }

    @Test
    fun aBothAxesContainerReportsBothAxesInEveryScrollEvent() {
        val s = scene(1, axes = NveTables.Values.ScrollAxes.BOTH).node(7, 6, 10f, 150f, 500f, 300f)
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
    fun losingItsAccessibilityRowClearsSelection() {
        val s = scene(1)
        s.set(s.table(NveTables.Accessibility.KEY, NveTables.Accessibility.WORDS), 5, NveTables.Accessibility.SELECTED, NveTables.Values.AriaTriState.TRUE)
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
        s1.set(s1.table(NveTables.Accessibility.KEY, NveTables.Accessibility.WORDS), 5, NveTables.Accessibility.CHECKED, NveTables.Values.AriaTriState.TRUE)
        apply(s1)
        val infoTrue = nodeInfo(view(s1, 5))
        assertTrue("TRUE sets isCheckable", infoTrue.isCheckable)
        assertTrue("TRUE sets isChecked=true", infoTrue.isChecked)

        val s2 = scene(2).also { it.dirty = intArrayOf(5) }
        s2.set(s2.table(NveTables.Accessibility.KEY, NveTables.Accessibility.WORDS), 5, NveTables.Accessibility.CHECKED, NveTables.Values.AriaTriState.FALSE)
        apply(s2)
        val infoFalse = nodeInfo(view(s2, 5))
        assertTrue("FALSE keeps isCheckable", infoFalse.isCheckable)
        assertFalse("FALSE sets isChecked=false", infoFalse.isChecked)

        val s3 = scene(3).also { it.dirty = intArrayOf(5) }
        s3.set(s3.table(NveTables.Accessibility.KEY, NveTables.Accessibility.WORDS), 5, NveTables.Accessibility.CHECKED, NveTables.Values.AriaTriState.MIXED)
        apply(s3)
        val infoMixed = nodeInfo(view(s3, 5))
        assertTrue("MIXED keeps isCheckable", infoMixed.isCheckable)
        assertFalse("MIXED falls back to isChecked=false on API < 36", infoMixed.isChecked)
    }

    @Test
    fun disabledAndHiddenNodesTakeNoInput() {
        val s = scene(1)
        val interaction = s.table(NveTables.Interaction.KEY, NveTables.Interaction.WORDS)
        s.set(interaction, 4, NveTables.Interaction.DISABLED, 1)
        val visual = s.table(NveTables.Visual.KEY, NveTables.Visual.WORDS)
        s.set(visual, 5, NveTables.Visual.VISIBILITY, NveTables.Values.Visibility.HIDDEN).set(visual, 5, NveTables.Visual.OPACITY, 1f)
        apply(s)
        assertFalse("interaction.disabled disables the EditText", view(s, 4).isEnabled)
        assertEquals(View.INVISIBLE, view(s, 5).visibility)
        val enabled = scene(2).also { it.dirty = intArrayOf(4) }
        apply(enabled)
        assertTrue(view(enabled, 4).isEnabled)
    }

    @Test
    fun dirtyResourcesRebindOnlyTheirViews() {
        host.resources[9] = imageSourceBytes(1, byteArrayOf(1, 2, 3))
        apply(scene(1))
        assertEquals(listOf(9), host.resourceCalls)
        apply(scene(2).also { it.dirty = intArrayOf(3) })
        assertEquals("clean resources are not re-read", listOf(9), host.resourceCalls)
        apply(scene(3).also { it.dirty = intArrayOf(); it.dirtyResources.add(9) })
        assertEquals("a dirty id rebinds its image", listOf(9, 9), host.resourceCalls)
        apply(scene(4).also { it.dirty = intArrayOf(); it.dirtyResources.add(11) })
        assertEquals("unrelated dirty ids touch nothing", listOf(9, 9), host.resourceCalls)
        apply(scene(5).also { it.dirty = intArrayOf(8); it.dirtyResources.add(9) })
        assertEquals("a dirty image showing a dirty resource decodes once", listOf(9, 9, 9), host.resourceCalls)

        // Canvas node: FlatResource draw list paints, dirty rewrite updates it, foreign kind clears it.
        fun fillRectDrawList(rgba: Int): ByteBuffer = ByteBuffer.allocate(28).order(ByteOrder.LITTLE_ENDIAN)
            .putInt(1).putInt(DrawList.OP_FILL_RECT).putFloat(0f).putFloat(0f).putFloat(16f).putFloat(16f).putInt(rgba)
            .also { it.flip() }
        fun canvasScene(frameId: Long): TestScene = TestScene(frameId = frameId, epoch = 2)
            .node(2, 1, 0f, 0f, 16f, 16f)
            .also { it.set(it.table(NveModuleTables.Canvas.KEY, NveModuleTables.Canvas.WORDS), 2, NveModuleTables.Canvas.DRAW_LIST, 12) }
        fun sample(v: View): Int = Bitmap.createBitmap(16, 16, Bitmap.Config.ARGB_8888).let { bmp ->
            layout(v, 16, 16)
            v.draw(AndroidCanvas(bmp))
            bmp.getPixel(8, 8)
        }
        host.resources[12] = fillRectDrawList(0xFF0000FF.toInt()) // red in RGBA wire order
        host.resourceKinds[12] = DrawList.KIND
        apply(canvasScene(1))
        val canvasView = view(canvasScene(1), 2) as NveCanvasView
        assertEquals("canvas paints FlatResource FillRect", AndroidColor.RED, sample(canvasView))
        host.resources[12] = fillRectDrawList(0xFFFF0000.toInt()) // blue in RGBA wire order
        apply(canvasScene(2).also { it.dirty = intArrayOf(); it.dirtyResources.add(12) })
        assertEquals("dirty draw-list resource rebinds canvas", AndroidColor.BLUE, sample(canvasView))
        host.resourceKinds[12] = ImageSource.KIND
        apply(canvasScene(3).also { it.dirty = intArrayOf(); it.dirtyResources.add(12) })
        assertEquals("foreign resource kind clears canvas", 0, sample(canvasView))

        // Android NveCanvasView caps nested clip depth at 64 with overflow tracking.
        val deepOps = DrawList.MAX_CLIP_DEPTH + 2 + 2 + 1 + 1 + 1
        val deepBuf = ByteBuffer.allocate(DrawList.HEADER_SIZE + (DrawList.MAX_CLIP_DEPTH + 2) * 20 + 3 * 4 + 2 * 24)
            .order(ByteOrder.LITTLE_ENDIAN)
            .putInt(deepOps)
        repeat(DrawList.MAX_CLIP_DEPTH - 1) {
            deepBuf.putInt(DrawList.OP_CLIP_RECT).putFloat(0f).putFloat(0f).putFloat(16f).putFloat(16f)
        }
        deepBuf.putInt(DrawList.OP_CLIP_RECT).putFloat(0f).putFloat(0f).putFloat(6f).putFloat(6f)
            .putInt(DrawList.OP_CLIP_RECT).putFloat(0f).putFloat(0f).putFloat(2f).putFloat(2f)
            .putInt(DrawList.OP_CLIP_RECT).putFloat(0f).putFloat(0f).putFloat(1f).putFloat(1f)
            .putInt(DrawList.OP_RESTORE_CLIP)
            .putInt(DrawList.OP_RESTORE_CLIP)
            .putInt(DrawList.OP_FILL_RECT).putFloat(0f).putFloat(0f).putFloat(16f).putFloat(16f).putInt(0xFF0000FF.toInt())
            .putInt(DrawList.OP_RESTORE_CLIP)
            .putInt(DrawList.OP_FILL_RECT).putFloat(10f).putFloat(10f).putFloat(4f).putFloat(4f).putInt(0xFFFF0000.toInt())
            .also { it.flip() }
        canvasView.setDrawList(deepBuf)
        val bmp = Bitmap.createBitmap(16, 16, Bitmap.Config.ARGB_8888)
        val c = AndroidCanvas(bmp)
        val beforeSaves = c.saveCount
        layout(canvasView, 16, 16)
        canvasView.draw(c)
        assertEquals("canvas saveCount balanced after 66 nested clips", beforeSaves, c.saveCount)
        assertEquals("inside clip #64", AndroidColor.RED, bmp.getPixel(3, 3))
        assertEquals("clip #64 stays active after 2 overflow restores", 0, bmp.getPixel(8, 8))
        assertEquals("3rd restore pops clip #64", AndroidColor.BLUE, bmp.getPixel(12, 12))
    }
}
