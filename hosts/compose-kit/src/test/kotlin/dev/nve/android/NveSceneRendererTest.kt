package dev.nve.android

import android.graphics.Bitmap
import android.graphics.Canvas as AndroidCanvas
import android.graphics.Color as AndroidColor
import android.graphics.Insets as AndroidInsets
import android.graphics.Rect as AndroidRect
import android.text.InputType
import android.text.SpannableString
import android.view.DisplayCutout
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.View
import android.view.ViewGroup
import android.view.WindowInsets
import android.view.WindowManager
import android.view.inputmethod.BaseInputConnection
import android.view.inputmethod.EditorInfo
import android.widget.EditText
import android.widget.FrameLayout
import android.widget.HorizontalScrollView
import android.widget.ScrollView
import android.widget.TextView
import dev.nve.compose.TestScene
import dev.nve.compose.imageSourceBytes
import dev.nve.compose.isEvent
import dev.nve.host.DrawList
import dev.nve.host.EventRingReader
import dev.nve.host.EventRingWriter
import dev.nve.host.FrameHost
import dev.nve.host.ImageSource
import dev.nve.host.Key64
import dev.nve.host.generated.NveAbi
import dev.nve.host.generated.NveModuleTables
import dev.nve.host.generated.NveTables
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotSame
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import java.nio.ByteBuffer
import java.nio.ByteOrder

/** Records what the renderer sends (validated `NVEV` v2 batches) and serves resources by id. */
private class FakeFrameHost : FrameHost {
    val rings = ArrayList<EventRingReader>()
    val resources = HashMap<Int, ByteBuffer>()
    val resourceKinds = HashMap<Int, Key64>()
    val resourceCalls = ArrayList<Int>()
    private var kind = Key64.ZERO
    var synchronous = false
    /** Runs inside [send] after the events are recorded: a local app's frame in answer. */
    var answer: (() -> Unit)? = null

    override fun send(writer: FrameHost.EventWriter): Int {
        val ring = EventRingWriter(ByteBuffer.allocate(1024), 1)
        writer.write(ring)
        rings.add(EventRingReader().attach(ring.buffer().array().copyOf(ring.length())))
        answer?.invoke()
        return 0
    }

    override fun dispatchesSynchronously(): Boolean = synchronous

    override fun scrollBy(nodeId: Int, dx: Float, dy: Float): Int = 0

    override fun resource(id: Int): ByteBuffer? {
        resourceCalls.add(id)
        kind = resourceKinds[id] ?: ImageSource.KIND
        return resources[id]?.duplicate()
    }

    override fun resourceKind(): Key64 = kind

    /** `(x, y)` of every scroll event sent. */
    fun scrolls(): List<Pair<Float, Float>> =
        rings.filter { it.isEvent(NveAbi.TABLE_SCROLL, NveAbi.SCROLL_EVENT_SCROLL) }
            .map { it.payloadF32(0, 0) to it.payloadF32(0, 1) }
}

/** `NveSceneRenderer` + `NveViewStyle` on real Android Views (Robolectric). */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class NveSceneRendererTest {
    private val context: android.content.Context = RuntimeEnvironment.getApplication()
    private val root = FrameLayout(context)
    private val renderer = NveSceneRenderer(context, root, 1f)
    private val host = FakeFrameHost()

    /** Root(1) → column(2) → [title(3), input(4), label(5), scroll(6) → [row(7)], image(8)]. */
    private fun scene(frameId: Long, epoch: Int = 0, axes: Int = NveTables.Values.ScrollAxes.VERTICAL): TestScene {
        val s = TestScene(frameId = frameId, epoch = epoch)
            .node(2, 1, 0f, 0f, 300f, 400f)
            .node(3, 2, 10f, 10f, 200f, 30f)
            .node(4, 2, 10f, 50f, 200f, 40f)
            .node(5, 2, 10f, 100f, 200f, 30f)
            .node(6, 2, 10f, 150f, 200f, 80f)
            .node(7, 6, 10f, 150f, 200f, 300f)
            .node(8, 2, 10f, 240f, 64f, 64f)
        val text = s.table(NveTables.Text.KEY, NveTables.Text.WORDS)
        s.set(text, 3, NveTables.Text.TEXT, "Title").set(text, 5, NveTables.Text.TEXT, "Label").set(text, 7, NveTables.Text.TEXT, "Row")
        val input = s.table(NveTables.TextInput.KEY, NveTables.TextInput.WORDS)
        s.set(input, 4, NveTables.TextInput.VALUE, "draft")
        val scroll = s.table(NveTables.Scroll.KEY, NveTables.Scroll.WORDS)
        s.set(scroll, 6, NveTables.Scroll.AXES, axes)
        val image = s.table(NveTables.Image.KEY, NveTables.Image.WORDS)
        s.set(image, 8, NveTables.Image.SRC, 9)
        return s
    }

    private fun apply(s: TestScene) = renderer.apply(s.reader(), host)

    private fun view(s: TestScene, index: Int): View = renderer.viewOf(s.id(index))!!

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
        // Keep-alive: a closed overlay's subtree is realized but detached (never in the content tree).
        val dialogView = renderer.viewOf(closed.id(4))!!
        val childView = renderer.viewOf(closed.id(5))!!
        assertEquals(null, dialogView.parent)
        assertSame(dialogView, childView.parent)
        assertEquals(View.IMPORTANT_FOR_ACCESSIBILITY_AUTO, renderer.contentRoot().importantForAccessibility)

        val modalFlags = dev.nve.host.generated.NveRuntimeAbi.OVERLAY_FLAG_MODAL or
            dev.nve.host.generated.NveRuntimeAbi.OVERLAY_FLAG_BACKDROP_SCRIM or
            dev.nve.host.generated.NveRuntimeAbi.OVERLAY_FLAG_LIGHT_DISMISS
        val opened = tree(2L).overlay(4, 40f, 60f, 200f, 120f, modalFlags, 1).facts(closeTarget = 4, topmostModal = 4)
        opened.set(opened.table(NveTables.Overlay.KEY, NveTables.Overlay.WORDS), 4, NveTables.Overlay.OPTIONS, 1 or 2 or 4 or 64)
        opened.dirty = intArrayOf(4)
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
        assertTrue(down(10f, 10f))
        assertEquals(1, host.rings.size)
        val r = host.rings.last()
        assertEquals(dev.nve.host.generated.NveAbi.TABLE_CUSTOM, r.table(0))
        assertEquals("close", r.customName(0))
        assertEquals(opened.id(4), r.node(0))
        assertTrue((r.flags(0) and dev.nve.host.generated.NveAbi.EVENT_FLAG_NO_BUBBLE) != 0)

        // Closing keeps the dialog views alive but detached and restores contentRoot a11y + focus.
        val closed2 = tree(3L).hiddenOverlay(4)
        closed2.dirty = intArrayOf(4)
        apply(closed2)
        assertSame(dialogView, renderer.viewOf(closed2.id(4)))
        assertEquals(null, dialogView.parent)
        assertEquals(0, renderer.overlayRoot().childCount)
        assertEquals(0, renderer.closeTarget())
        assertEquals(View.IMPORTANT_FOR_ACCESSIBILITY_AUTO, renderer.contentRoot().importantForAccessibility)
        assertEquals(ViewGroup.FOCUS_AFTER_DESCENDANTS, renderer.contentRoot().descendantFocusability)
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
    fun aLocalAppRejectingAnEditShowsItsValueAgainButPairedTypingStays() {
        val s = scene(1)
        apply(s)
        val edit = view(s, 4) as EditText
        host.synchronous = true
        edit.setText("draftx")
        assertEquals("rejected: the app kept its value", "draft", edit.text.toString())

        host.answer = {
            apply(scene(2).also {
                it.set(it.table(NveTables.TextInput.KEY, NveTables.TextInput.WORDS), 4, NveTables.TextInput.VALUE, "drafty")
                it.dirty = intArrayOf(4)
            })
        }
        edit.setText("drafty")
        assertEquals("accepted within send", "drafty", edit.text.toString())

        host.answer = null
        host.synchronous = false
        edit.setText("typed")
        assertEquals("paired: the echo comes later", "typed", edit.text.toString())
        assertEquals(3, host.rings.count { it.isEvent(NveAbi.TABLE_TEXT_INPUT, NveAbi.TEXT_INPUT_EVENT_CHANGE) })
    }

    @Test
    fun secureInputsAreMaskedForEveryKind() {
        val number = InputType.TYPE_CLASS_NUMBER
        val password = InputType.TYPE_NUMBER_VARIATION_PASSWORD
        val decimal = InputType.TYPE_NUMBER_FLAG_DECIMAL
        assertEquals(number or decimal, NveViewStyle.inputType(false, false, NveTables.Values.InputKind.NUMBER))
        assertEquals(number or decimal or password, NveViewStyle.inputType(true, false, NveTables.Values.InputKind.NUMBER))
        assertEquals(InputType.TYPE_CLASS_PHONE, NveViewStyle.inputType(false, false, NveTables.Values.InputKind.TEL))
        assertEquals(number or password, NveViewStyle.inputType(true, false, NveTables.Values.InputKind.TEL))
        assertEquals(
            InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_PASSWORD,
            NveViewStyle.inputType(true, true, NveTables.Values.InputKind.EMAIL) and InputType.TYPE_TEXT_FLAG_MULTI_LINE.inv(),
        )

        val s = scene(1)
        s.set(s.table(NveTables.TextInput.KEY, NveTables.TextInput.WORDS), 4, NveTables.TextInput.SECURE, 1)
            .set(s.table(NveTables.TextInput.KEY, NveTables.TextInput.WORDS), 4, NveTables.TextInput.INPUT_KIND, NveTables.Values.InputKind.TEL)
        apply(s)
        val edit = view(s, 4) as EditText
        assertEquals(number or password, edit.inputType)
        assertTrue("digits are masked", edit.transformationMethod is android.text.method.PasswordTransformationMethod)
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
    fun hardwareEnterAndImeActionsSubmitExactlyOnce() {
        assertTrue(NveSceneRenderer.isSubmit(EditorInfo.IME_ACTION_DONE, null))
        assertFalse(NveSceneRenderer.isSubmit(EditorInfo.IME_NULL, null))
        assertTrue(NveSceneRenderer.isSubmit(EditorInfo.IME_NULL, KeyEvent(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_ENTER)))
        assertFalse("the ACTION_UP half is not a second submit", NveSceneRenderer.isSubmit(EditorInfo.IME_NULL, KeyEvent(KeyEvent.ACTION_UP, KeyEvent.KEYCODE_ENTER)))
        assertFalse(NveSceneRenderer.isSubmit(EditorInfo.IME_NULL, KeyEvent(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_A)))

        val s = scene(1)
        apply(s)
        val edit = view(s, 4) as EditText
        edit.onEditorAction(EditorInfo.IME_ACTION_DONE)
        val submits = host.rings.filter { it.isEvent(NveAbi.TABLE_TEXT_INPUT, NveAbi.TEXT_INPUT_EVENT_SUBMIT) }
        assertEquals(1, submits.size)
        assertEquals(s.id(4), submits.last().node(0))
    }

    @Test
    fun appRewritesKeepTheCaretAndRendererWritesAreNotInput() {
        val s = scene(1)
        apply(s)
        val edit = view(s, 4) as EditText
        edit.setSelection(2)
        val rewritten = scene(2).also {
            it.set(it.table(NveTables.TextInput.KEY, NveTables.TextInput.WORDS), 4, NveTables.TextInput.VALUE, "DRAFT")
            it.dirty = intArrayOf(4)
        }
        apply(rewritten)
        assertEquals("DRAFT", edit.text.toString())
        assertEquals("the caret stays where it was", 2, edit.selectionStart)
        assertTrue("renderer writes are not text changes", host.rings.none { it.isEvent(NveAbi.TABLE_TEXT_INPUT, NveAbi.TEXT_INPUT_EVENT_CHANGE) })
        edit.setText("typed\uD83D")
        val typed = host.rings.last { it.isEvent(NveAbi.TABLE_TEXT_INPUT, NveAbi.TEXT_INPUT_EVENT_CHANGE) }
        assertEquals("a lone surrogate is sent as U+FFFD (5 + 3 UTF-8 bytes)", 8, typed.bytesLen(0))
        assertEquals("typed\uFFFD", typed.text(0))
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

    @Test
    fun singleRunParagraphPreservesInlineStyleAndRtlAlignmentAndMultiTokenFontFamily() {
        // P1-A: Single-run paragraph where inline child overrides root style (red, bold, underline, kern)
        // must render via SpannableStringBuilder rather than falling back to plain root TextView text.
        val s = TestScene(frameId = 1, epoch = 7)
            .node(2, 1, 0f, 0f, 240f, 36f)
            .node(3, 2, 0f, 0f, 0f, 0f).inline(3)
            .paragraph(
                2,
                dev.nve.host.PackedSceneBuilder.RunSpec(
                    "Link", 3, 0xFF0000FF.toInt(), 0, 18f, 3f, 0f, "", 700, 0,
                    0, NveTables.Values.TextDecoration.UNDERLINE, 0, 0,
                ),
            )
        apply(s)
        val tv = view(s, 2) as TextView
        assertEquals("Link", tv.text.toString())
        assertTrue("1-run paragraph must render as Spanned", tv.text is android.text.Spanned)
        val sp = tv.text as android.text.Spanned
        val fgSpans = sp.getSpans(0, sp.length, android.text.style.ForegroundColorSpan::class.java)
        assertEquals(1, fgSpans.size)
        assertEquals(AndroidColor.RED, fgSpans[0].foregroundColor)
        val ulSpans = sp.getSpans(0, sp.length, android.text.style.UnderlineSpan::class.java)
        assertEquals(1, ulSpans.size)

        // P2-B: RTL START/END alignment sets Gravity fallback (for apps without supportsRtl) AND
        // TEXT_DIRECTION_RTL + TEXT_ALIGNMENT_TEXT_START / TEXT_ALIGNMENT_TEXT_END (when supportsRtl=true).
        NveViewStyle.applyParagraphLayout(
            tv, NveTables.Values.TextAlign.START, dev.nve.host.generated.NveRuntimeAbi.BASE_DIR_RTL,
        )
        assertEquals(android.view.Gravity.TOP or android.view.Gravity.RIGHT, tv.gravity)
        NveViewStyle.applyParagraphLayout(
            tv, NveTables.Values.TextAlign.END, dev.nve.host.generated.NveRuntimeAbi.BASE_DIR_RTL,
        )
        assertEquals(android.view.Gravity.TOP or android.view.Gravity.LEFT, tv.gravity)
        val appInfo = tv.context.applicationInfo
        val prevFlags = appInfo.flags
        appInfo.flags = prevFlags or android.content.pm.ApplicationInfo.FLAG_SUPPORTS_RTL
        try {
            val rtlTv = TextView(tv.context)
            NveViewStyle.applyParagraphLayout(
                rtlTv, NveTables.Values.TextAlign.START, dev.nve.host.generated.NveRuntimeAbi.BASE_DIR_RTL,
            )
            layout(rtlTv, 240, 36)
            assertEquals(View.TEXT_DIRECTION_RTL, rtlTv.textDirection)
            assertEquals(View.TEXT_ALIGNMENT_TEXT_START, rtlTv.textAlignment)
            NveViewStyle.applyParagraphLayout(
                rtlTv, NveTables.Values.TextAlign.END, dev.nve.host.generated.NveRuntimeAbi.BASE_DIR_RTL,
            )
            layout(rtlTv, 240, 36)
            assertEquals(View.TEXT_DIRECTION_RTL, rtlTv.textDirection)
            assertEquals(View.TEXT_ALIGNMENT_TEXT_END, rtlTv.textAlignment)
        } finally {
            appInfo.flags = prevFlags
        }

        // P2-B: Multi-token CSS font-family stack falls through uninstalled names to generic families.
        assertEquals(android.graphics.Typeface.MONOSPACE, NveTextMeasurer.baseTypeface("\"JetBrains Mono\", monospace"))
        assertEquals(android.graphics.Typeface.SERIF, NveTextMeasurer.baseTypeface("'NonExistentFont', serif"))
    }

    @Test
    fun allSixteenAutofillHintsAndUnsetApplyCorrectImportantForAutofill() {
        val expected = listOf(
            NveTables.Values.AutofillHint.NAME to View.AUTOFILL_HINT_NAME,
            NveTables.Values.AutofillHint.GIVEN_NAME to "personGivenName",
            NveTables.Values.AutofillHint.FAMILY_NAME to "personFamilyName",
            NveTables.Values.AutofillHint.EMAIL to View.AUTOFILL_HINT_EMAIL_ADDRESS,
            NveTables.Values.AutofillHint.USERNAME to View.AUTOFILL_HINT_USERNAME,
            NveTables.Values.AutofillHint.CURRENT_PASSWORD to View.AUTOFILL_HINT_PASSWORD,
            NveTables.Values.AutofillHint.NEW_PASSWORD to "newPassword",
            NveTables.Values.AutofillHint.ONE_TIME_CODE to "smsOTPCode",
            NveTables.Values.AutofillHint.TEL to View.AUTOFILL_HINT_PHONE,
            NveTables.Values.AutofillHint.STREET_ADDRESS to "streetAddress",
            NveTables.Values.AutofillHint.POSTAL_CODE to View.AUTOFILL_HINT_POSTAL_CODE,
            NveTables.Values.AutofillHint.COUNTRY to "addressCountry",
            NveTables.Values.AutofillHint.CC_NUMBER to View.AUTOFILL_HINT_CREDIT_CARD_NUMBER,
            NveTables.Values.AutofillHint.CC_EXP to View.AUTOFILL_HINT_CREDIT_CARD_EXPIRATION_DATE,
            NveTables.Values.AutofillHint.CC_CSC to View.AUTOFILL_HINT_CREDIT_CARD_SECURITY_CODE,
        )

        var frame = 1L
        // Absent autofill -> IMPORTANT_FOR_AUTOFILL_AUTO, null hints.
        val unset = scene(frame++)
        apply(unset)
        val edit = view(unset, 4) as EditText
        assertEquals(View.IMPORTANT_FOR_AUTOFILL_AUTO, edit.importantForAutofill)
        assertEquals(null, edit.autofillHints)

        // Explicit OFF -> IMPORTANT_FOR_AUTOFILL_NO, null hints.
        val off = scene(frame++).also {
            it.set(it.table(NveTables.TextInput.KEY, NveTables.TextInput.WORDS), 4, NveTables.TextInput.AUTOFILL, NveTables.Values.AutofillHint.OFF)
            it.dirty = intArrayOf(4)
        }
        apply(off)
        assertEquals(View.IMPORTANT_FOR_AUTOFILL_NO, edit.importantForAutofill)
        assertEquals(null, edit.autofillHints)

        for ((hint, expectedStr) in expected) {
            val next = scene(frame++).also {
                it.set(it.table(NveTables.TextInput.KEY, NveTables.TextInput.WORDS), 4, NveTables.TextInput.AUTOFILL, hint)
                it.dirty = intArrayOf(4)
            }
            apply(next)
            assertEquals("hint=$hint importance", View.IMPORTANT_FOR_AUTOFILL_YES, edit.importantForAutofill)
            assertEquals("hint=$hint value", listOf(expectedStr), edit.autofillHints?.toList())
        }
    }

    @Test
    fun inputModesImeOptionsAndMaxLengthApplyCorrectly() {
        assertEquals(
            InputType.TYPE_CLASS_NUMBER,
            NveViewStyle.inputType(false, false, NveTables.Values.InputKind.TEXT, NveTables.Values.InputMode.NUMERIC, -1),
        )
        assertEquals(
            InputType.TYPE_CLASS_NUMBER or InputType.TYPE_NUMBER_FLAG_DECIMAL,
            NveViewStyle.inputType(false, false, NveTables.Values.InputKind.TEXT, NveTables.Values.InputMode.DECIMAL, -1),
        )
        assertEquals(
            InputType.TYPE_CLASS_PHONE,
            NveViewStyle.inputType(false, false, NveTables.Values.InputKind.TEXT, NveTables.Values.InputMode.TEL, -1),
        )
        assertEquals(
            InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_EMAIL_ADDRESS,
            NveViewStyle.inputType(false, false, NveTables.Values.InputKind.TEXT, NveTables.Values.InputMode.EMAIL, -1),
        )
        assertEquals(
            InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_URI,
            NveViewStyle.inputType(false, false, NveTables.Values.InputKind.TEXT, NveTables.Values.InputMode.URL, -1),
        )
        assertEquals(
            InputType.TYPE_CLASS_NUMBER or InputType.TYPE_NUMBER_VARIATION_PASSWORD,
            NveViewStyle.inputType(true, false, NveTables.Values.InputKind.TEXT, NveTables.Values.InputMode.NUMERIC, -1),
        )
        assertEquals(
            InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_CAP_WORDS,
            NveViewStyle.inputType(false, false, NveTables.Values.InputKind.TEXT, NveTables.Values.InputMode.TEXT, NveTables.Values.AutofillHint.NAME),
        )
        assertEquals(
            EditorInfo.IME_ACTION_SEARCH or EditorInfo.IME_FLAG_NO_EXTRACT_UI,
            NveViewStyle.imeOptions(false, NveTables.Values.InputKind.TEXT, NveTables.Values.InputMode.SEARCH),
        )
        assertEquals(
            EditorInfo.IME_ACTION_NONE or EditorInfo.IME_FLAG_NO_EXTRACT_UI,
            NveViewStyle.imeOptions(true, NveTables.Values.InputKind.TEXT, NveTables.Values.InputMode.SEARCH),
        )
        assertEquals(
            EditorInfo.IME_ACTION_DONE or EditorInfo.IME_FLAG_NO_EXTRACT_UI,
            NveViewStyle.imeOptions(false, NveTables.Values.InputKind.TEXT, NveTables.Values.InputMode.TEXT),
        )

        val s1 = scene(1).also {
            val inp = it.table(NveTables.TextInput.KEY, NveTables.TextInput.WORDS)
            it.set(inp, 4, NveTables.TextInput.INPUT_MODE, NveTables.Values.InputMode.SEARCH)
            it.set(inp, 4, NveTables.TextInput.MAX_LENGTH, 6)
        }
        apply(s1)
        val edit = view(s1, 4) as EditText
        assertEquals(EditorInfo.IME_ACTION_SEARCH or EditorInfo.IME_FLAG_NO_EXTRACT_UI, edit.imeOptions)
        assertEquals(1, edit.filters.size)
        assertEquals(6, (edit.filters[0] as NveViewStyle.GraphemeLengthFilter).max)
        edit.setText("12345678")
        assertEquals("GraphemeLengthFilter clamps overlong ASCII edits", "123456", edit.text.toString())

        // ZWJ family emoji counts as 1 grapheme cluster (not 5 UTF-16 code units).
        val zwj = "\uD83D\uDC68\u200D\uD83D\uDC69\u200D\uD83D\uDC67"
        val sixGraphemes = "$zwj$zwj${zwj}abc"
        edit.setText("$sixGraphemes$zwj")
        assertEquals("GraphemeLengthFilter counts ZWJ emoji as 1 grapheme", sixGraphemes, edit.text.toString())

        // Active IME composing span is never truncated mid-composition.
        val composing = SpannableString("にほんごとてもながい")
        BaseInputConnection.setComposingSpans(composing)
        val filteredComposing = edit.filters[0].filter(composing, 0, composing.length, edit.text, 0, edit.text.length)
        assertEquals("IME composing span passes through untouched", null, filteredComposing)

        val s2 = scene(2).also { it.dirty = intArrayOf(4) }
        apply(s2)
        assertEquals("clearing maxLength removes filter", 0, edit.filters.size)
    }

    @Test
    fun gboardComposingTextClampsOnFinishComposingSubmitAndBlur() {
        val s1 = scene(1).also {
            val inp = it.table(NveTables.TextInput.KEY, NveTables.TextInput.WORDS)
            it.set(inp, 4, NveTables.TextInput.VALUE, "")
            it.set(inp, 4, NveTables.TextInput.MAX_LENGTH, 4)
        }
        apply(s1)
        val edit = view(s1, 4) as EditText
        val ic = edit.onCreateInputConnection(EditorInfo()) ?: BaseInputConnection(edit, true)

        // 1. Gboard predictive composing word exceeds maxLength mid-preedit, then finishComposingText()
        //    removes SPAN_COMPOSING without calling InputFilter.filter() -> SpanWatcher clamps to 4
        //    graphemes, emits textChange("hell"), and Done submits "hell" without duplicate textChange.
        assertTrue(ic.setComposingText("helloworld", 1))
        assertEquals("preedit stays unclamped while composing", "helloworld", edit.text.toString())
        assertTrue(
            "no unclamped textChange emitted mid-composition",
            host.rings.none { it.isEvent(NveAbi.TABLE_TEXT_INPUT, NveAbi.TEXT_INPUT_EVENT_CHANGE) },
        )

        assertTrue(ic.finishComposingText())
        assertEquals("finishComposingText clamps committed text to maxLength", "hell", edit.text.toString())
        val changesAfterFinish = host.rings.filter { it.isEvent(NveAbi.TABLE_TEXT_INPUT, NveAbi.TEXT_INPUT_EVENT_CHANGE) }
        assertEquals(1, changesAfterFinish.size)
        assertEquals("hell", changesAfterFinish.last().text(0))

        edit.onEditorAction(EditorInfo.IME_ACTION_DONE)
        val submitsAfterDone = host.rings.filter { it.isEvent(NveAbi.TABLE_TEXT_INPUT, NveAbi.TEXT_INPUT_EVENT_SUBMIT) }
        assertEquals(1, submitsAfterDone.size)
        assertEquals("hell", submitsAfterDone.last().text(0))
        assertEquals(
            "submit after finishComposingText must not duplicate textChange",
            1,
            host.rings.count { it.isEvent(NveAbi.TABLE_TEXT_INPUT, NveAbi.TEXT_INPUT_EVENT_CHANGE) },
        )

        // 2. Submitting directly while Gboard still holds a composing span flushes, clamps, and submits.
        edit.setText("")
        host.rings.clear()
        assertTrue(ic.setComposingText("abcdefgh", 1))
        assertEquals("abcdefgh", edit.text.toString())
        edit.onEditorAction(EditorInfo.IME_ACTION_DONE)
        assertEquals("direct submit clamps composing text", "abcd", edit.text.toString())
        val directChanges = host.rings.filter { it.isEvent(NveAbi.TABLE_TEXT_INPUT, NveAbi.TEXT_INPUT_EVENT_CHANGE) }
        val directSubmits = host.rings.filter { it.isEvent(NveAbi.TABLE_TEXT_INPUT, NveAbi.TEXT_INPUT_EVENT_SUBMIT) }
        assertEquals(1, directChanges.size)
        assertEquals("abcd", directChanges.last().text(0))
        assertEquals(1, directSubmits.size)
        assertEquals("abcd", directSubmits.last().text(0))

        // 3. Blurring directly while Gboard holds a composing span flushes and clamps before blur.
        edit.setText("")
        host.rings.clear()
        assertTrue(ic.setComposingText("wxyz1234", 1))
        assertEquals("wxyz1234", edit.text.toString())
        edit.onFocusChangeListener?.onFocusChange(edit, false)
        assertEquals("blur clamps composing text", "wxyz", edit.text.toString())
        val blurChanges = host.rings.filter { it.isEvent(NveAbi.TABLE_TEXT_INPUT, NveAbi.TEXT_INPUT_EVENT_CHANGE) }
        assertEquals(1, blurChanges.size)
        assertEquals("wxyz", blurChanges.last().text(0))
        assertTrue(host.rings.last().isEvent(NveAbi.TABLE_INTERACTION, NveAbi.INTERACTION_EVENT_BLUR))
    }

    @Test
    fun multiKeystrokeGboardCjkCommitAndControlledComposingNeverCrashOrLeakMidPreedit() {
        // 1. Multi-keystroke Gboard sequence on maxLength = 4 past maxLength + 2:
        //    "h" -> "he" -> "hel" -> "hell" -> "hello" -> "hellow" -> finishComposingText().
        //    Must never throw IndexOutOfBoundsException during replaceText, emit 0 mid-composition
        //    textChange events, preserve "hellow" while composing, then clamp to "hell" once.
        val s1 = scene(1).also {
            val inp = it.table(NveTables.TextInput.KEY, NveTables.TextInput.WORDS)
            it.set(inp, 4, NveTables.TextInput.VALUE, "")
            it.set(inp, 4, NveTables.TextInput.MAX_LENGTH, 4)
        }
        apply(s1)
        val edit = view(s1, 4) as EditText
        val ic = edit.onCreateInputConnection(EditorInfo())
        assertTrue("EditText supplies EditableInputConnection", ic != null)

        for (step in listOf("h", "he", "hel", "hell", "hello", "hellow")) {
            assertTrue("setComposingText($step)", ic!!.setComposingText(step, 1))
            assertEquals("composing buffer holds $step", step, edit.text.toString())
            assertTrue(
                "0 mid-composition textChange on step '$step'",
                host.rings.none { it.isEvent(NveAbi.TABLE_TEXT_INPUT, NveAbi.TEXT_INPUT_EVENT_CHANGE) },
            )
        }
        assertTrue(ic!!.finishComposingText())
        assertEquals("finishComposingText clamps 'hellow' -> 'hell'", "hell", edit.text.toString())
        val gboardChanges = host.rings.filter { it.isEvent(NveAbi.TABLE_TEXT_INPUT, NveAbi.TEXT_INPUT_EVENT_CHANGE) }
        assertEquals(1, gboardChanges.size)
        assertEquals("hell", gboardChanges.last().text(0))

        // 2. CJK candidate replacement from over-limit preedit on maxLength = 4:
        //    setComposingText("あいうえお", 1) -> commitText("柿", 1)
        //    Must never throw IndexOutOfBoundsException or emit bogus "あいうえ" intermediate event.
        edit.setText("")
        host.rings.clear()
        assertTrue(ic.setComposingText("あいうえお", 1))
        assertEquals("あいうえお", edit.text.toString())
        assertTrue(host.rings.none { it.isEvent(NveAbi.TABLE_TEXT_INPUT, NveAbi.TEXT_INPUT_EVENT_CHANGE) })
        assertTrue(ic.commitText("柿", 1))
        assertEquals("柿", edit.text.toString())
        val cjkChanges = host.rings.filter { it.isEvent(NveAbi.TABLE_TEXT_INPUT, NveAbi.TEXT_INPUT_EVENT_CHANGE) }
        assertEquals("exactly one committed CJK textChange", 1, cjkChanges.size)
        assertEquals("柿", cjkChanges.last().text(0))

        // 3. Synchronous rejecting controlled input (maxLength = 0) across consecutive
        //    setComposingText calls: zero crash and zero mid-composition textChange/revert.
        val s2 = scene(2).also {
            val inp = it.table(NveTables.TextInput.KEY, NveTables.TextInput.WORDS)
            it.set(inp, 4, NveTables.TextInput.VALUE, "locked")
            it.set(inp, 4, NveTables.TextInput.MAX_LENGTH, 0)
            it.dirty = intArrayOf(4)
        }
        apply(s2)
        host.synchronous = true
        host.answer = null  // app rejects edits by leaving n.value == "locked"
        host.rings.clear()
        val ic2 = edit.onCreateInputConnection(EditorInfo())
        assertTrue(ic2 != null)
        assertTrue(ic2!!.setComposingText("a", 1))
        assertTrue(ic2.setComposingText("ab", 1))
        assertTrue(ic2.setComposingText("abc", 1))
        assertTrue(
            "rejecting controlled input receives 0 mid-composition textChange",
            host.rings.none { it.isEvent(NveAbi.TABLE_TEXT_INPUT, NveAbi.TEXT_INPUT_EVENT_CHANGE) },
        )
        assertTrue(ic2.finishComposingText())
        val ctrlChanges = host.rings.filter { it.isEvent(NveAbi.TABLE_TEXT_INPUT, NveAbi.TEXT_INPUT_EVENT_CHANGE) }
        assertEquals("single textChange on composition finish", 1, ctrlChanges.size)
        assertEquals("rejected controlled input snaps back safely after batch", "locked", edit.text.toString())
    }

    @Test
    fun userSelectTogglesNativeTextViewSelectionHandlesAndInherits() {
        val s1 = scene(1).also {
            val typo = it.table(NveTables.Typography.KEY, NveTables.Typography.WORDS)
            it.set(typo, 2, NveTables.Typography.USER_SELECT, NveTables.Values.UserSelect.TEXT)
            it.set(typo, 5, NveTables.Typography.USER_SELECT, NveTables.Values.UserSelect.NONE)
        }
        apply(s1)
        val title = view(s1, 3) as TextView
        val label = view(s1, 5) as TextView
        assertTrue("node 3 inherits UserSelect.TEXT from column 2", title.isTextSelectable)
        assertTrue("non-pressable selectable TextView keeps isClickable=true for Android selection", title.isClickable)
        assertFalse("node 5 overrides to UserSelect.NONE", label.isTextSelectable)

        // Multi-frame reconcile on a non-pressable selectable text MUST keep isClickable=true.
        val s1b = scene(2).also {
            val typo = it.table(NveTables.Typography.KEY, NveTables.Typography.WORDS)
            it.set(typo, 2, NveTables.Typography.USER_SELECT, NveTables.Values.UserSelect.TEXT)
            it.set(typo, 5, NveTables.Typography.USER_SELECT, NveTables.Values.UserSelect.NONE)
            it.dirty = intArrayOf(3)
        }
        apply(s1b)
        assertTrue("reconcile preserves isClickable=true on selectable text", title.isClickable)

        // Pressable TextView transitioning TEXT -> NONE must preserve isClickable=true.
        val s2 = scene(3).also {
            val typo = it.table(NveTables.Typography.KEY, NveTables.Typography.WORDS)
            it.set(typo, 5, NveTables.Typography.USER_SELECT, NveTables.Values.UserSelect.ALL)
            val inter = it.table(NveTables.Interaction.KEY, NveTables.Interaction.WORDS)
            it.setEvents(inter, 5, NveTables.Interaction.EVENTS_WORD, NveTables.Values.InteractionEventSet.PRESS)
            it.dirty = intArrayOf(3, 5)
        }
        apply(s2)
        assertFalse("node 3 reverts to Auto (not selectable)", title.isTextSelectable)
        assertTrue("node 5 switches to UserSelect.ALL (selectable)", label.isTextSelectable)
        assertTrue("pressable selectable text is clickable", label.isClickable)

        val s3 = scene(4).also {
            val typo = it.table(NveTables.Typography.KEY, NveTables.Typography.WORDS)
            it.set(typo, 5, NveTables.Typography.USER_SELECT, NveTables.Values.UserSelect.NONE)
            val inter = it.table(NveTables.Interaction.KEY, NveTables.Interaction.WORDS)
            it.setEvents(inter, 5, NveTables.Interaction.EVENTS_WORD, NveTables.Values.InteractionEventSet.PRESS)
            it.dirty = intArrayOf(5)
        }
        apply(s3)
        assertFalse("node 5 switches to NONE", label.isTextSelectable)
        assertTrue("pressable node transitioning TEXT -> NONE keeps isClickable=true", label.isClickable)
    }

    @Test
    fun windowInsetsBridgeEncodesDeduplicatesAndClampsLocalOcclusion() {
        assertTrue(NveWindowInsetsBridge.detectOsAdjustsResize(WindowManager.LayoutParams.SOFT_INPUT_ADJUST_RESIZE))
        assertFalse(NveWindowInsetsBridge.detectOsAdjustsResize(WindowManager.LayoutParams.SOFT_INPUT_ADJUST_NOTHING))
        assertFalse(NveWindowInsetsBridge.detectOsAdjustsResize(WindowManager.LayoutParams.SOFT_INPUT_ADJUST_PAN))

        // Partial embedded view ending 100px above screen bottom under a 300px IME -> 200px local overlap.
        assertEquals(200f, NveWindowInsetsBridge.clampLocalBottomOcclusionPx(900, 1000, 300), 0.01f)
        assertEquals(0f, NveWindowInsetsBridge.clampLocalBottomOcclusionPx(600, 1000, 300), 0.01f)

        val pushes = ArrayList<Triple<Int, Int, ByteArray>>()
        val bridge = NveWindowInsetsBridge(root, 2f, false) { svc, ev, bytes ->
            pushes.add(Triple(svc, ev, bytes.copyOf()))
        }
        val shown = WindowInsets.Builder()
            .setInsets(WindowInsets.Type.statusBars(), AndroidInsets.of(0, 96, 0, 0))
            .setInsets(WindowInsets.Type.navigationBars(), AndroidInsets.of(0, 0, 0, 68))
            .setInsets(WindowInsets.Type.ime(), AndroidInsets.of(0, 0, 0, 640))
            .setVisible(WindowInsets.Type.ime(), true)
            .build()
        bridge.applyInsetsApi30(root, shown, 250)
        assertEquals(2, pushes.size)

        val safePush = pushes[0]
        assertEquals(NveAbi.SERVICE_WINDOW, safePush.first)
        assertEquals(NveAbi.EVENT_WINDOW_SAFE_AREA_INSETS, safePush.second)
        assertEquals(NveAbi.WINDOW_SAFE_AREA_INSETS_BYTES, safePush.third.size)
        val safeBb = ByteBuffer.wrap(safePush.third).order(ByteOrder.LITTLE_ENDIAN)
        assertEquals(48f, safeBb.getFloat(0), 0.01f)
        assertEquals(0f, safeBb.getFloat(4), 0.01f)
        assertEquals(34f, safeBb.getFloat(8), 0.01f)
        assertEquals(0f, safeBb.getFloat(12), 0.01f)

        val kbPush = pushes[1]
        assertEquals(NveAbi.SERVICE_WINDOW, kbPush.first)
        assertEquals(NveAbi.EVENT_WINDOW_KEYBOARD_INSETS, kbPush.second)
        assertEquals(NveAbi.WINDOW_KEYBOARD_INSETS_BYTES, kbPush.third.size)
        val kbBb = ByteBuffer.wrap(kbPush.third).order(ByteOrder.LITTLE_ENDIAN)
        assertEquals(320f, kbBb.getFloat(0), 0.01f)
        assertEquals(250, kbBb.getShort(4).toInt() and 0xFFFF)
        assertEquals(NveAbi.KEYBOARD_INSET_FLAG_VISIBLE, kbBb.getShort(6).toInt() and 0xFFFF)

        // Identical insets deduplicate cleanly (0 extra pushes).
        bridge.applyInsetsApi30(root, shown, 250)
        assertEquals("deduplicated steady-state insets", 2, pushes.size)

        // Keyboard hide pushes height=0, flags=0 (safe area unchanged -> deduped).
        val hidden = WindowInsets.Builder()
            .setInsets(WindowInsets.Type.statusBars(), AndroidInsets.of(0, 96, 0, 0))
            .setInsets(WindowInsets.Type.navigationBars(), AndroidInsets.of(0, 0, 0, 68))
            .setInsets(WindowInsets.Type.ime(), AndroidInsets.NONE)
            .setVisible(WindowInsets.Type.ime(), false)
            .build()
        bridge.applyInsetsApi30(root, hidden, 0)
        assertEquals(3, pushes.size)
        val hideBb = ByteBuffer.wrap(pushes[2].third).order(ByteOrder.LITTLE_ENDIAN)
        assertEquals(0f, hideBb.getFloat(0), 0.01f)
        assertEquals(0, hideBb.getShort(6).toInt() and 0xFFFF)

        // During an active IME animation (`onPrepare` -> `onProgress` -> `onEnd`), `applyInsetsApi30`
        // must NOT jump to final IME height on frame 0; only `onProgress` and `onEnd` advance IME.
        bridge.onImeAnimationPrepared()
        bridge.applyInsetsApi30(root, shown, 250)
        assertEquals("imeAnimating suppresses frame-0 IME jump in onApplyWindowInsets", 3, pushes.size)

        val midAnim = WindowInsets.Builder()
            .setInsets(WindowInsets.Type.ime(), AndroidInsets.of(0, 0, 0, 320))
            .setVisible(WindowInsets.Type.ime(), true)
            .build()
        bridge.onImeAnimationProgress(root, midAnim)
        assertEquals(4, pushes.size)
        val midBb = ByteBuffer.wrap(pushes[3].third).order(ByteOrder.LITTLE_ENDIAN)
        assertEquals(160f, midBb.getFloat(0), 0.01f)

        bridge.onImeAnimationEnded(shown)
        assertEquals(5, pushes.size)
        val endBb = ByteBuffer.wrap(pushes[4].third).order(ByteOrder.LITTLE_ENDIAN)
        assertEquals(320f, endBb.getFloat(0), 0.01f)

        // Legacy API 28+ DisplayCutout merge preserves notch safe-area insets.
        val legacyPushes = ArrayList<Triple<Int, Int, ByteArray>>()
        val legacyBridge = NveWindowInsetsBridge(root, 2f, false) { svc, ev, bytes ->
            legacyPushes.add(Triple(svc, ev, bytes.copyOf()))
        }
        val cutout = DisplayCutout(AndroidInsets.of(0, 120, 0, 0), null, null, null, null)
        @Suppress("DEPRECATION")
        val legacyInsets = WindowInsets.Builder()
            .setSystemWindowInsets(AndroidInsets.of(0, 48, 0, 60))
            .setDisplayCutout(cutout)
            .build()
        legacyBridge.applySafeAreaLegacy(legacyInsets)
        assertEquals(1, legacyPushes.size)
        val legacyBb = ByteBuffer.wrap(legacyPushes[0].third).order(ByteOrder.LITTLE_ENDIAN)
        assertEquals("DisplayCutout top (120px / 2 = 60dp) merges over 48px system bar", 60f, legacyBb.getFloat(0), 0.01f)
        assertEquals(30f, legacyBb.getFloat(8), 0.01f)
    }

    private fun layout(v: View, w: Int, h: Int) {
        v.measure(View.MeasureSpec.makeMeasureSpec(w, View.MeasureSpec.EXACTLY), View.MeasureSpec.makeMeasureSpec(h, View.MeasureSpec.EXACTLY))
        v.layout(0, 0, w, h)
    }
}
