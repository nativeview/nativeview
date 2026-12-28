package io.github.nativeview.modules.textinput

import android.view.inputmethod.BaseInputConnection
import android.view.inputmethod.EditorInfo
import android.widget.EditText
import android.widget.FrameLayout
import io.github.nativeview.android.NvSceneRenderer
import io.github.nativeview.android.TestScene
import io.github.nativeview.android.isEvent
import io.github.nativeview.host.EventRingReader
import io.github.nativeview.host.EventRingWriter
import io.github.nativeview.host.FrameHost
import io.github.nativeview.host.Key64
import io.github.nativeview.modules.textinput.generated.NvTextInputSelectionPolicy
import io.github.nativeview.modules.textinput.generated.NvTextInputTables.TextInput
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import java.nio.ByteBuffer

/** Robolectric verification of `nv.text_input` selection tracking and `selection_gen` sync on Android Views. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class NvTextInputAndroidSelectionTest {
    private lateinit var root: FrameLayout
    private lateinit var renderer: NvSceneRenderer
    private lateinit var host: RecordingHost

    private class RecordingHost : FrameHost {
        val rings = ArrayList<EventRingReader>()
        var synchronous = false
        var answer: ((EventRingReader) -> Unit)? = null

        override fun send(writer: FrameHost.EventWriter): Int {
            val ring = EventRingWriter(ByteBuffer.allocate(1024), 1)
            writer.write(ring)
            val reader = EventRingReader().attach(ring.buffer().array().copyOf(ring.length()))
            rings.add(reader)
            answer?.invoke(reader)
            return 0
        }

        override fun dispatchesSynchronously(): Boolean = synchronous
        override fun scrollBy(nodeId: Int, dx: Float, dy: Float): Int = 0
        override fun pressHit(x: Float, y: Float): Long = 0L
        override fun resource(id: Int): ByteBuffer? = null
        override fun resourceKind(): Key64 = Key64.ZERO
    }

    @Before
    fun setUp() {
        val context = RuntimeEnvironment.getApplication()
        root = FrameLayout(context)
        renderer = NvSceneRenderer(context, root, 1f)
        renderer.registerComponent(NvTextInputAndroidComponent())
        host = RecordingHost()
    }

    private fun scene(
        frameId: Long,
        value: String = "",
        valueGen: Int = 0,
        selectionStart: Int = 0,
        selectionEnd: Int = 0,
        selectionGen: Int = 0,
        listeners: Int = TextInput.Listeners.CHANGE or TextInput.Listeners.SELECTION_CHANGE,
        dirty: IntArray? = null,
    ): TestScene {
        val s = TestScene(frameId = frameId)
            .node(2, 1, 0f, 0f, 300f, 400f)
            .node(4, 2, 10f, 50f, 200f, 40f)
        val inp = s.table(TextInput.KEY, TextInput.WORDS)
        s.set(inp, 4, TextInput.VALUE, value)
        if (valueGen != 0) s.set(inp, 4, TextInput.VALUE_GEN, valueGen)
        if (selectionStart != 0) s.set(inp, 4, TextInput.SELECTION_START, selectionStart)
        if (selectionEnd != 0) s.set(inp, 4, TextInput.SELECTION_END, selectionEnd)
        if (selectionGen != 0) s.set(inp, 4, TextInput.SELECTION_GEN, selectionGen)
        if (listeners != 0) s.setEvents(inp, 4, TextInput.EVENTS_WORD, listeners)
        s.dirty = dirty
        return s
    }

    private fun apply(s: TestScene) = renderer.apply(s.reader(), host)
    private fun edit(s: TestScene): EditText = renderer.viewOf(s.id(4)) as EditText

    @Test
    fun emitsSelectionChangeWithMultibyteDirectionalPayloadAndGatedByListener() {
        // "a😀漢b": UTF-8 bytes a=0..1, 😀=1..5, 漢=5..8, b=8..9; UTF-16: a=0..1, 😀=1..3, 漢=3..4, b=4..5
        val s1 = scene(1, value = "a\uD83D\uDE00\u6F22b", listeners = TextInput.Listeners.CHANGE)
        apply(s1)
        val edit = edit(s1)
        assertTrue("no SelectionChange on mount", host.rings.isEmpty())

        // Without SELECTION_CHANGE listener bit, moving selection emits nothing.
        edit.setSelection(1, 4)
        assertTrue("listener bit gates SelectionChange", host.rings.isEmpty())

        // Enable SELECTION_CHANGE listener and select backward from end of 'b' (u16=5) to after 'a' (u16=1).
        apply(scene(2, value = "a\uD83D\uDE00\u6F22b", dirty = intArrayOf(4)))
        edit.setSelection(5, 1)
        val selEvents = host.rings.filter { it.isEvent(TextInput.KEY, TextInput.Event.SELECTION_CHANGE) }
        assertEquals(1, selEvents.size)
        val ev = selEvents.single()
        assertEquals(s1.id(4), ev.node(0))
        assertEquals(9, ev.payloadU32(0, 0)) // anchor = end of "b" (9 UTF-8 bytes)
        assertEquals(1, ev.payloadU32(0, 1)) // focus = after "a" (1 UTF-8 byte)
        assertEquals(NvTextInputSelectionPolicy.TEXT_INPUT_EVENT_SELECTION_PRESENT, ev.payloadU32(0, 2))
        assertEquals(0, ev.payloadU32(0, 3))
        assertEquals(0, ev.bytesLen(0))

        // Repeating the same selection emits no duplicate event.
        edit.setSelection(5, 1)
        assertEquals(1, host.rings.count { it.isEvent(TextInput.KEY, TextInput.Event.SELECTION_CHANGE) })
    }

    @Test
    fun controlledSelectionGenAppliesAfterValueSyncClampsSurrogatesAndSuppressesEcho() {
        // Initial mount with non-zero selection_gen applies immediately with zero echo.
        // "a😀b": bytes a=0..1, 😀=1..5, b=5..6; u16: a=0..1, 😀=1..3, b=3..4
        val s1 = scene(1, value = "a\uD83D\uDE00b", selectionStart = 1, selectionEnd = 5, selectionGen = 1)
        apply(s1)
        val edit = edit(s1)
        assertEquals(1, edit.selectionStart)
        assertEquals(3, edit.selectionEnd)
        assertTrue("controlled mount selection must not echo", host.rings.isEmpty())

        // Same frame: update value AND bump selection_gen with mid-emoji & out-of-bounds UTF-8 offsets (backward).
        // "x😀y": bytes x=0..1, 😀=1..5, y=5..6; u16: x=0..1, 😀=1..3, y=3..4
        // selectionStart=99 -> clamped to u16 4 (6 bytes); selectionEnd=3 (mid-emoji) -> floored to u16 1 (1 byte).
        val s2 = scene(
            frameId = 2,
            value = "x\uD83D\uDE00y",
            valueGen = 1,
            selectionStart = 99,
            selectionEnd = 3,
            selectionGen = 2,
            dirty = intArrayOf(4),
        )
        apply(s2)
        assertEquals("x\uD83D\uDE00y", edit.text.toString())
        assertEquals(4, edit.selectionStart)
        assertEquals(1, edit.selectionEnd)
        assertTrue("controlled value + selection_gen must not echo", host.rings.isEmpty())

        // Unchanged selection_gen leaves user's new caret untouched.
        edit.setSelection(3)
        assertEquals(1, host.rings.count { it.isEvent(TextInput.KEY, TextInput.Event.SELECTION_CHANGE) })
        val userSel = host.rings.last()
        assertEquals(5, userSel.payloadU32(0, 0))
        assertEquals(5, userSel.payloadU32(0, 1))
        assertEquals(NvTextInputSelectionPolicy.TEXT_INPUT_EVENT_SELECTION_PRESENT, userSel.payloadU32(0, 2))

        apply(
            scene(
                frameId = 3,
                value = "x\uD83D\uDE00y",
                valueGen = 1,
                selectionStart = 0,
                selectionEnd = 0,
                selectionGen = 2,
                dirty = intArrayOf(4),
            ),
        )
        assertEquals("unchanged selection_gen keeps user caret", 3, edit.selectionStart)
        assertEquals("unchanged selection_gen keeps user caret", 3, edit.selectionEnd)
        assertEquals(1, host.rings.count { it.isEvent(TextInput.KEY, TextInput.Event.SELECTION_CHANGE) })

        // selection_gen == 0 is host-owned; subsequent bump to 1 re-applies.
        apply(
            scene(
                frameId = 4,
                value = "x\uD83D\uDE00y",
                valueGen = 1,
                selectionStart = 0,
                selectionEnd = 1,
                selectionGen = 0,
                dirty = intArrayOf(4),
            ),
        )
        assertEquals(3, edit.selectionStart)
        apply(
            scene(
                frameId = 5,
                value = "x\uD83D\uDE00y",
                valueGen = 1,
                selectionStart = 0,
                selectionEnd = 1,
                selectionGen = 1,
                dirty = intArrayOf(4),
            ),
        )
        assertEquals(0, edit.selectionStart)
        assertEquals(1, edit.selectionEnd)
        assertEquals(1, host.rings.count { it.isEvent(TextInput.KEY, TextInput.Event.SELECTION_CHANGE) })
    }

    @Test
    fun userEditAttachesSelectionPayloadOnChangeWithoutDuplicateSelectionChange() {
        val s1 = scene(1, value = "a\uD83D\uDE00")
        apply(s1)
        val edit = edit(s1)
        edit.setSelection(edit.text.length) // move caret to end (u16=3, utf8=5)
        host.rings.clear()

        // Insert "!" at end via Editable -> caret advances to u16=4 (utf8=6).
        edit.text.insert(edit.text.length, "!")
        val changes = host.rings.filter { it.isEvent(TextInput.KEY, TextInput.Event.CHANGE) }
        val selChanges = host.rings.filter { it.isEvent(TextInput.KEY, TextInput.Event.SELECTION_CHANGE) }
        assertEquals(1, changes.size)
        assertEquals("a\uD83D\uDE00!", changes.single().text(0))
        assertEquals(6, changes.single().payloadU32(0, 0))
        assertEquals(6, changes.single().payloadU32(0, 1))
        assertEquals(NvTextInputSelectionPolicy.TEXT_INPUT_EVENT_SELECTION_PRESENT, changes.single().payloadU32(0, 2))
        assertEquals("post-edit selection already carried on Change; no duplicate SelectionChange", 0, selChanges.size)
    }

    @Test
    fun imeCompositionSuppressesSelectionChangeAndReplaysDeferredSelectionGenOnCancel() {
        val s1 = scene(1, value = "hello", valueGen = 1, selectionGen = 1, selectionStart = 5, selectionEnd = 5)
        apply(s1)
        val edit = edit(s1)
        val ic = edit.onCreateInputConnection(EditorInfo()) ?: BaseInputConnection(edit, true)
        host.rings.clear()

        // Composing text and moving selection during composition emits zero SelectionChange.
        assertTrue(ic.setComposingText("world", 1))
        assertTrue(ic.setSelection(2, 4))
        assertEquals(0, host.rings.count { it.isEvent(TextInput.KEY, TextInput.Event.SELECTION_CHANGE) })
        assertEquals(0, host.rings.count { it.isEvent(TextInput.KEY, TextInput.Event.CHANGE) })

        // App bumps selection_gen while IME composition is active -> deferred until cancel.
        apply(
            scene(
                frameId = 2,
                value = "hello",
                valueGen = 1,
                selectionStart = 1,
                selectionEnd = 4,
                selectionGen = 2,
                dirty = intArrayOf(4),
            ),
        )
        assertEquals("active composing text untouched", "helloworld", edit.text.toString())

        // Cancel composition back to "hello": deferred selection_gen replays (1..4) with zero echo.
        assertTrue(ic.setComposingText("", 1))
        assertTrue(ic.finishComposingText())
        assertEquals("hello", edit.text.toString())
        assertEquals(1, edit.selectionStart)
        assertEquals(4, edit.selectionEnd)
        assertEquals(0, host.rings.count { it.isEvent(TextInput.KEY, TextInput.Event.SELECTION_CHANGE) })
    }

    @Test
    fun synchronousVerdictAppliesTransformedValueAndSelectionGenAtomically() {
        val s1 = scene(1, value = "ab")
        apply(s1)
        val edit = edit(s1)
        edit.setSelection(2)
        host.rings.clear()
        host.synchronous = true
        host.answer = { ring ->
            if (ring.isEvent(TextInput.KEY, TextInput.Event.CHANGE)) {
                apply(
                    scene(
                        frameId = 2,
                        value = "[abc]",
                        valueGen = 1,
                        selectionStart = 1,
                        selectionEnd = 4,
                        selectionGen = 1,
                        dirty = intArrayOf(4),
                    ),
                )
            }
        }

        edit.text.insert(2, "c")
        assertEquals("[abc]", edit.text.toString())
        assertEquals(1, edit.selectionStart)
        assertEquals(4, edit.selectionEnd)
        assertEquals(1, host.rings.count { it.isEvent(TextInput.KEY, TextInput.Event.CHANGE) })
        assertEquals(0, host.rings.count { it.isEvent(TextInput.KEY, TextInput.Event.SELECTION_CHANGE) })
    }

    @Test
    fun synchronousRejectionAppliesRequestedSelectionGenOntoRestoredText() {
        val s1 = scene(1, value = "hello")
        apply(s1)
        val edit = edit(s1)
        edit.setSelection(5)
        host.rings.clear()
        host.synchronous = true
        var answered = 0
        host.answer = { ring ->
            if (ring.isEvent(TextInput.KEY, TextInput.Event.CHANGE)) {
                answered++
                // App rejects the edit (value unchanged, no value_gen bump) and requests caret (3, 3).
                apply(scene(frameId = 2, value = "hello", selectionStart = 3, selectionEnd = 3, selectionGen = 1, dirty = intArrayOf(4)))
            }
        }

        edit.text.clear()
        assertEquals(1, answered)
        assertEquals("rejected edit restores app value", "hello", edit.text.toString())
        assertEquals("requested selection clamps against the restored text, not the cleared edit", 3, edit.selectionStart)
        assertEquals(3, edit.selectionEnd)
        assertEquals(1, host.rings.count { it.isEvent(TextInput.KEY, TextInput.Event.CHANGE) })
        assertEquals("applied selection must not echo", 0, host.rings.count { it.isEvent(TextInput.KEY, TextInput.Event.SELECTION_CHANGE) })

        // The next frame repeating selection_gen = 1 leaves a later user caret alone.
        host.answer = null
        edit.setSelection(1)
        assertEquals(1, host.rings.count { it.isEvent(TextInput.KEY, TextInput.Event.SELECTION_CHANGE) })
        apply(scene(frameId = 3, value = "hello", selectionStart = 3, selectionEnd = 3, selectionGen = 1, dirty = intArrayOf(4)))
        assertEquals(1, edit.selectionStart)
        assertEquals(1, edit.selectionEnd)

        // selection_gen = 0 during the verdict hands selection back to the host: caret clamps naturally.
        edit.setSelection(5)
        host.answer = { ring ->
            if (ring.isEvent(TextInput.KEY, TextInput.Event.CHANGE)) {
                apply(scene(frameId = 4, value = "hello", selectionStart = 2, selectionEnd = 2, dirty = intArrayOf(4)))
            }
        }
        edit.text.insert(5, "!")
        assertEquals("hello", edit.text.toString())
        assertEquals("host-owned caret clamps to restored text", 5, edit.selectionStart)
        host.answer = null
        apply(scene(frameId = 5, value = "hello", selectionStart = 2, selectionEnd = 4, selectionGen = 1, dirty = intArrayOf(4)))
        assertEquals("gen 0 re-armed generation 1", 2, edit.selectionStart)
        assertEquals(4, edit.selectionEnd)
    }

    @Test
    fun imeCommitConsumesDeferredSelectionGenSoNextFrameDoesNotYankCaret() {
        for (synchronous in listOf(false, true)) {
            setUp()
            val s1 = scene(1, value = "hello")
            apply(s1)
            val edit = edit(s1)
            edit.setSelection(5)
            val ic = edit.onCreateInputConnection(EditorInfo()) ?: BaseInputConnection(edit, true)
            host.rings.clear()
            host.synchronous = synchronous

            assertTrue(ic.setComposingText("world", 1))
            // App requests caret (1, 1) with selection_gen = 1 while the IME is composing -> deferred.
            apply(scene(frameId = 2, value = "hello", selectionStart = 1, selectionEnd = 1, selectionGen = 1, dirty = intArrayOf(4)))
            assertEquals("helloworld", edit.text.toString())

            // Accepting app: its verdict frame echoes the committed text and still carries selection_gen = 1.
            host.answer = { ring ->
                if (ring.isEvent(TextInput.KEY, TextInput.Event.CHANGE)) {
                    apply(scene(frameId = 3, value = ring.text(0), selectionStart = 1, selectionEnd = 1, selectionGen = 1, dirty = intArrayOf(4)))
                }
            }
            assertTrue(ic.finishComposingText())
            assertEquals("helloworld", edit.text.toString())
            assertEquals(1, host.rings.count { it.isEvent(TextInput.KEY, TextInput.Event.CHANGE) })
            assertEquals("sync=$synchronous: commit keeps the user's caret", 10, edit.selectionStart)
            assertEquals(10, edit.selectionEnd)

            host.answer = null
            apply(scene(frameId = 4, value = "helloworld", selectionStart = 1, selectionEnd = 1, selectionGen = 1, dirty = intArrayOf(4)))
            assertEquals("sync=$synchronous: stale selection_gen must not yank the caret", 10, edit.selectionStart)
            assertEquals(10, edit.selectionEnd)

            // A new generation still applies.
            apply(scene(frameId = 5, value = "helloworld", selectionStart = 2, selectionEnd = 7, selectionGen = 2, dirty = intArrayOf(4)))
            assertEquals(2, edit.selectionStart)
            assertEquals(7, edit.selectionEnd)
            assertEquals(0, host.rings.count { it.isEvent(TextInput.KEY, TextInput.Event.SELECTION_CHANGE) })
        }
    }

    @Test
    fun selectionRectSubtractsAncestorScrollOffset() {
        val ctx = org.robolectric.RuntimeEnvironment.getApplication()
        val scroller = android.widget.ScrollView(ctx)
        val content = FrameLayout(ctx).apply { minimumHeight = 300 }
        val edit = NvEditText(ctx)
        edit.setText("hello world")
        edit.setSelection(5)
        content.addView(edit, FrameLayout.LayoutParams(240, 40).apply { leftMargin = 10; topMargin = 40 })
        scroller.addView(content, FrameLayout.LayoutParams(300, 300))
        val wSpec = android.view.View.MeasureSpec.makeMeasureSpec(300, android.view.View.MeasureSpec.EXACTLY)
        val hSpec = android.view.View.MeasureSpec.makeMeasureSpec(100, android.view.View.MeasureSpec.EXACTLY)
        scroller.measure(wSpec, hSpec)
        scroller.layout(0, 0, 300, 100)
        edit.measure(
            android.view.View.MeasureSpec.makeMeasureSpec(240, android.view.View.MeasureSpec.EXACTLY),
            android.view.View.MeasureSpec.makeMeasureSpec(40, android.view.View.MeasureSpec.EXACTLY),
        )
        edit.layout(10, 40, 250, 80)
        val outBefore = IntArray(6)
        assertTrue(NvTextInputSelectionRect.measureEditText(edit, 1f, NvTextInputSelectionRect.LIVE_QUERY_SENTINEL, NvTextInputSelectionRect.LIVE_QUERY_SENTINEL, false, 0, outBefore))
        val yBefore = java.lang.Float.intBitsToFloat(outBefore[1])
        scroller.scrollTo(0, 25)
        assertEquals(25, scroller.scrollY)
        val outAfter = IntArray(6)
        assertTrue(NvTextInputSelectionRect.measureEditText(edit, 1f, NvTextInputSelectionRect.LIVE_QUERY_SENTINEL, NvTextInputSelectionRect.LIVE_QUERY_SENTINEL, false, 0, outAfter))
        val yAfter = java.lang.Float.intBitsToFloat(outAfter[1])
        assertEquals(yBefore - 25f, yAfter, 0.5f)
    }

    @Test
    fun selectionRectSoftWrapLineEndDoesNotSnapToNextLineStart() {
        val text = "hello world!"
        val paint = android.text.TextPaint()
        val ltrDirs = android.text.StaticLayout.Builder.obtain(text, 0, text.length, paint, 60).build().getLineDirections(0)
        // Two soft-wrapped 6-char lines [0, 6) and [6, 12) at 10px/char; getPrimaryHorizontal(6) returns 0f (line 1 start).
        val layout = object : android.text.Layout(text, paint, 60, Alignment.ALIGN_NORMAL, 1f, 0f) {
            override fun getLineCount(): Int = 2
            override fun getLineTop(line: Int): Int = line * 20
            override fun getLineDescent(line: Int): Int = 4
            override fun getLineStart(line: Int): Int = when (line) { 0 -> 0; 1 -> 6; else -> 12 }
            override fun getParagraphDirection(line: Int): Int = DIR_LEFT_TO_RIGHT
            override fun getLineContainsTab(line: Int): Boolean = false
            override fun getLineDirections(line: Int): Directions = ltrDirs
            override fun getTopPadding(): Int = 0
            override fun getBottomPadding(): Int = 0
            override fun getEllipsisStart(line: Int): Int = 0
            override fun getEllipsisCount(line: Int): Int = 0
            override fun getLineLeft(line: Int): Float = 0f
            override fun getLineRight(line: Int): Float = 60f
            override fun getPrimaryHorizontal(offset: Int): Float = ((offset % 6) * 10).toFloat()
            override fun getSecondaryHorizontal(offset: Int): Float = getPrimaryHorizontal(offset)
        }
        val out = IntArray(6)
        NvTextInputSelectionRect.measureLayout(layout, text.length, 0f, 0f, 100f, 60f, 0f, 0f, 1f, 2, 6, false, 7, out)
        val rx = java.lang.Float.intBitsToFloat(out[0])
        val ry = java.lang.Float.intBitsToFloat(out[1])
        val rw = java.lang.Float.intBitsToFloat(out[2])
        val rh = java.lang.Float.intBitsToFloat(out[3])
        assertEquals(20f, rx, 0.5f)
        assertEquals(0f, ry, 0.5f)
        assertEquals(40f, rw, 0.5f)
        assertEquals(20f, rh, 0.5f)
    }
}
