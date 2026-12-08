package io.github.nativeview.modules.textinput

import android.graphics.Typeface
import android.text.SpannableString
import android.text.Spanned
import android.text.style.BackgroundColorSpan
import android.text.style.ForegroundColorSpan
import android.text.style.StrikethroughSpan
import android.text.style.StyleSpan
import android.text.style.TypefaceSpan
import android.text.style.UnderlineSpan
import android.view.inputmethod.BaseInputConnection
import android.view.inputmethod.EditorInfo
import android.widget.EditText
import android.widget.FrameLayout
import io.github.nativeview.android.NvSceneRenderer
import io.github.nativeview.android.TestScene
import io.github.nativeview.host.EventRingReader
import io.github.nativeview.host.EventRingWriter
import io.github.nativeview.host.FrameHost
import io.github.nativeview.host.Key64
import io.github.nativeview.modules.textinput.NvTextInputSpans.Span
import io.github.nativeview.modules.textinput.generated.NvTextInputTables.TextInput
import io.github.nativeview.modules.textinput.generated.NvTextInputValues.InputKind
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import java.nio.ByteBuffer

/** Robolectric tests for `nv.res.text_input_spans` inside [NvTextInputAndroidComponent]. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class NvTextInputAndroidSpansTest {
    private lateinit var root: FrameLayout
    private lateinit var renderer: NvSceneRenderer
    private lateinit var host: ResourceHost

    private class ResourceHost : FrameHost {
        val resources = HashMap<Int, Pair<Key64, ByteArray>>()
        private var lastKind: Key64 = Key64.ZERO

        fun putSpans(id: Int, spans: List<Span>) {
            resources[id] = TextInput.SPANS_RESOURCE_KIND to NvTextInputSpans.encode(spans)
        }

        override fun send(writer: FrameHost.EventWriter): Int {
            val ring = EventRingWriter(ByteBuffer.allocate(512), 1)
            writer.write(ring)
            EventRingReader().attach(ring.buffer().array().copyOf(ring.length()))
            return 0
        }

        override fun dispatchesSynchronously(): Boolean = false
        override fun scrollBy(nodeId: Int, dx: Float, dy: Float): Int = 0
        override fun pressHit(x: Float, y: Float): Long = 0L

        override fun resource(id: Int): ByteBuffer? {
            val entry = resources[id] ?: run {
                lastKind = Key64.ZERO
                return null
            }
            lastKind = entry.first
            return ByteBuffer.wrap(entry.second)
        }

        override fun resourceKind(): Key64 = lastKind
    }

    @Before
    fun setUp() {
        val context = RuntimeEnvironment.getApplication()
        root = FrameLayout(context)
        renderer = NvSceneRenderer(context, root, 1f)
        renderer.registerComponent(NvTextInputAndroidComponent())
        host = ResourceHost()
    }

    private fun scene(
        frameId: Long,
        value: String,
        spansId: Int = 0,
        secure: Boolean = false,
        inputKind: Int = InputKind.TEXT,
        epoch: Int = 0,
    ): TestScene {
        val s = TestScene(frameId = frameId, epoch = epoch)
            .node(2, 1, 0f, 0f, 300f, 400f)
            .node(4, 2, 10f, 50f, 200f, 40f)
        val inp = s.table(TextInput.KEY, TextInput.WORDS)
        s.set(inp, 4, TextInput.VALUE, value)
        if (spansId != 0) s.set(inp, 4, TextInput.SPANS, spansId)
        if (secure) s.set(inp, 4, TextInput.SECURE, 1)
        if (inputKind != InputKind.TEXT) s.set(inp, 4, TextInput.INPUT_KIND, inputKind)
        return s
    }

    private fun apply(s: TestScene) = renderer.apply(s.reader(), host)
    private fun edit(s: TestScene): EditText = renderer.viewOf(s.id(4)) as EditText

    @Test
    fun appliesAllRichSpanStylesAndClampsEmojiOffsets() {
        val text = "\uD83D\uDE80 **bold** `code` ~~del~~"
        // UTF-8 byte offsets: "🚀" = 0..4 (u16 0..2), " " = 4..5 (2..3), "**bold**" = 5..13 (3..11),
        // " " = 13..14 (11..12), "`code`" = 14..20 (12..18), " " = 20..21 (18..19), "~~del~~" = 21..28 (19..26)
        val blue = NvTextInputSpans.packRgba(37, 99, 235, 255)
        val gray = NvTextInputSpans.packRgba(226, 232, 240, 255)
        host.putSpans(
            10,
            listOf(
                Span(5, 13, blue, 0, 700, NvTextInputSpans.FLAG_ITALIC),
                Span(14, 20, 0, gray, 500, NvTextInputSpans.FLAG_MONOSPACE or NvTextInputSpans.FLAG_UNDERLINE),
                Span(21, 28, 0, 0, 0, NvTextInputSpans.FLAG_STRIKETHROUGH),
            ),
        )
        val s = scene(1, text, spansId = 10)
        apply(s)
        val ed = edit(s).text!!

        val fgs = ed.getSpans(0, ed.length, ForegroundColorSpan::class.java)
        assertEquals(1, fgs.size)
        assertEquals(NvTextInputSpans.rgbaToArgb(blue), fgs[0].foregroundColor)
        assertEquals(3, ed.getSpanStart(fgs[0]))
        assertEquals(11, ed.getSpanEnd(fgs[0]))
        assertEquals(Spanned.SPAN_EXCLUSIVE_EXCLUSIVE, ed.getSpanFlags(fgs[0]))

        val styles = ed.getSpans(0, ed.length, StyleSpan::class.java)
        assertEquals(1, styles.size)
        assertEquals(Typeface.BOLD_ITALIC, styles[0].style)
        assertEquals(3, ed.getSpanStart(styles[0]))
        assertEquals(11, ed.getSpanEnd(styles[0]))

        val bgs = ed.getSpans(0, ed.length, BackgroundColorSpan::class.java)
        assertEquals(1, bgs.size)
        assertEquals(NvTextInputSpans.rgbaToArgb(gray), bgs[0].backgroundColor)
        assertEquals(12, ed.getSpanStart(bgs[0]))
        assertEquals(18, ed.getSpanEnd(bgs[0]))

        val monos = ed.getSpans(0, ed.length, TypefaceSpan::class.java)
        assertEquals(1, monos.size)
        assertEquals("monospace", monos[0].family)
        assertEquals(12, ed.getSpanStart(monos[0]))
        assertEquals(18, ed.getSpanEnd(monos[0]))

        val weights = ed.getSpans(0, ed.length, NvTextInputSpanApplier.WeightTypefaceSpan::class.java)
        assertEquals(1, weights.size)
        assertEquals(500, weights[0].weight)
        assertEquals(12, ed.getSpanStart(weights[0]))
        assertEquals(18, ed.getSpanEnd(weights[0]))

        val underlines = ed.getSpans(0, ed.length, UnderlineSpan::class.java)
        assertEquals(1, underlines.size)
        assertEquals(12, ed.getSpanStart(underlines[0]))
        assertEquals(18, ed.getSpanEnd(underlines[0]))

        val strikes = ed.getSpans(0, ed.length, StrikethroughSpan::class.java)
        assertEquals(1, strikes.size)
        assertEquals(19, ed.getSpanStart(strikes[0]))
        assertEquals(26, ed.getSpanEnd(strikes[0]))
    }

    @Test
    fun updatingAndClearingSpansPreservesSelectionAndImeComposingSpans() {
        val red = NvTextInputSpans.packRgba(220, 38, 38, 255)
        val green = NvTextInputSpans.packRgba(22, 163, 74, 255)
        host.putSpans(1, listOf(Span(0, 5, red, 0, 700, 0)))
        val s1 = scene(1, "hello ", spansId = 1)
        apply(s1)
        val edit = edit(s1)
        edit.setSelection(6)

        // Attach an active IME composing span at the end ("world").
        val ic = edit.onCreateInputConnection(EditorInfo()) ?: BaseInputConnection(edit, true)
        val composing = SpannableString("world")
        composing.setSpan(
            UnderlineSpan(),
            0,
            composing.length,
            Spanned.SPAN_EXCLUSIVE_EXCLUSIVE or Spanned.SPAN_COMPOSING,
        )
        assertTrue(ic.setComposingText(composing, 1))
        assertEquals("hello world", edit.text.toString())
        assertEquals(6, BaseInputConnection.getComposingSpanStart(edit.text))
        assertEquals(11, BaseInputConnection.getComposingSpanEnd(edit.text))

        // Update spans to a new resource: must swap ONLY our spans and keep IME composing + selection intact.
        host.putSpans(2, listOf(Span(0, 5, green, 0, 0, NvTextInputSpans.FLAG_ITALIC)))
        val s2 = scene(2, "hello ", spansId = 2).also { it.dirty = intArrayOf(4) }
        apply(s2)

        val ed = edit.text!!
        assertEquals("hello world", ed.toString())
        assertEquals(6, BaseInputConnection.getComposingSpanStart(ed))
        assertEquals(11, BaseInputConnection.getComposingSpanEnd(ed))
        assertEquals(11, edit.selectionStart)
        assertEquals(11, edit.selectionEnd)
        val fgs = ed.getSpans(0, ed.length, ForegroundColorSpan::class.java)
        assertEquals(1, fgs.size)
        assertEquals(NvTextInputSpans.rgbaToArgb(green), fgs[0].foregroundColor)
        val composingUnderlines = ed.getSpans(0, ed.length, UnderlineSpan::class.java)
            .filter { (ed.getSpanFlags(it) and Spanned.SPAN_COMPOSING) != 0 }
        assertEquals("IME composing underline must remain intact", 1, composingUnderlines.size)

        // Detach / unmount clears our spans cleanly.
        val detached = scene(3, "hello ", spansId = 0, epoch = 1)
        apply(detached)
        assertEquals(0, ed.getSpans(0, ed.length, ForegroundColorSpan::class.java).size)
        assertEquals(0, ed.getSpans(0, ed.length, StyleSpan::class.java).size)
    }

    @Test
    fun strictlySuppressesSpansOnSecureAndPasswordInputs() {
        val blue = NvTextInputSpans.packRgba(37, 99, 235, 255)
        host.putSpans(7, listOf(Span(0, 6, blue, 0, 700, NvTextInputSpans.FLAG_UNDERLINE)))

        // 1. secure=true suppresses spans even when spans resource is attached.
        val s1 = scene(1, "secret", spansId = 7, secure = true)
        apply(s1)
        val edit = edit(s1)
        assertEquals(0, edit.text!!.getSpans(0, edit.text!!.length, ForegroundColorSpan::class.java).size)
        assertEquals(0, edit.text!!.getSpans(0, edit.text!!.length, UnderlineSpan::class.java).size)

        // 2. Switching to plaintext applies spans.
        val s2 = scene(2, "secret", spansId = 7, secure = false).also { it.dirty = intArrayOf(4) }
        apply(s2)
        assertEquals(1, edit.text!!.getSpans(0, edit.text!!.length, ForegroundColorSpan::class.java).size)
        assertEquals(1, edit.text!!.getSpans(0, edit.text!!.length, UnderlineSpan::class.java).size)

        // 3. InputKind.PASSWORD (with secure=false) immediately strips all applied spans.
        val s3 = scene(3, "secret", spansId = 7, secure = false, inputKind = InputKind.PASSWORD)
            .also { it.dirty = intArrayOf(4) }
        apply(s3)
        assertEquals(0, edit.text!!.getSpans(0, edit.text!!.length, ForegroundColorSpan::class.java).size)
        assertEquals(0, edit.text!!.getSpans(0, edit.text!!.length, UnderlineSpan::class.java).size)
    }

    @Test
    fun inPlaceDirtyResourceUpdatesSpansOnCleanNode() {
        val red = NvTextInputSpans.packRgba(220, 38, 38, 255)
        val blue = NvTextInputSpans.packRgba(37, 99, 235, 255)
        host.putSpans(10, listOf(Span(0, 5, red, 0, 700, 0)))
        val s1 = scene(1, "hello", spansId = 10)
        apply(s1)
        val edit = edit(s1)
        val fgs1 = edit.text!!.getSpans(0, edit.text!!.length, ForegroundColorSpan::class.java)
        assertEquals(1, fgs1.size)
        assertEquals(NvTextInputSpans.rgbaToArgb(red), fgs1[0].foregroundColor)

        // Mutate resource 10 in place with clean node (empty dirty array) and dirtyResources = [10].
        host.putSpans(10, listOf(Span(0, 5, blue, 0, 0, NvTextInputSpans.FLAG_ITALIC)))
        val s2 = scene(2, "hello", spansId = 10).also {
            it.dirty = intArrayOf()
            it.dirtyResources.add(10)
        }
        apply(s2)
        val ed = edit.text!!
        val fgs2 = ed.getSpans(0, ed.length, ForegroundColorSpan::class.java)
        assertEquals(1, fgs2.size)
        assertEquals(NvTextInputSpans.rgbaToArgb(blue), fgs2[0].foregroundColor)
        val styles2 = ed.getSpans(0, ed.length, StyleSpan::class.java)
        assertEquals(1, styles2.size)
        assertEquals(Typeface.ITALIC, styles2[0].style)
    }

    @Test
    fun frameGapFullSyncRefreshesMutatedSpansWithoutDirtyResources() {
        val red = NvTextInputSpans.packRgba(220, 38, 38, 255)
        val green = NvTextInputSpans.packRgba(22, 163, 74, 255)
        host.putSpans(12, listOf(Span(0, 5, red, 0, 0, 0)))
        val s1 = scene(1, "hello", spansId = 12)
        apply(s1)
        val edit = edit(s1)
        assertEquals(
            NvTextInputSpans.rgbaToArgb(red),
            edit.text!!.getSpans(0, edit.text!!.length, ForegroundColorSpan::class.java).single().foregroundColor,
        )

        // Frame gap (1 -> 5) omits dirtyResources: sync(..., full = true) must re-decode resource 12.
        host.putSpans(12, listOf(Span(0, 5, green, 0, 0, NvTextInputSpans.FLAG_UNDERLINE)))
        val s5 = scene(5, "hello", spansId = 12).also { it.dirty = intArrayOf() }
        apply(s5)
        val ed = edit.text!!
        val fgs = ed.getSpans(0, ed.length, ForegroundColorSpan::class.java)
        assertEquals(1, fgs.size)
        assertEquals(NvTextInputSpans.rgbaToArgb(green), fgs[0].foregroundColor)
        assertEquals(1, ed.getSpans(0, ed.length, UnderlineSpan::class.java).size)
    }

    @Test
    fun inPlaceUserAndBatchEditsRestoreFullSpans() {
        val blue = NvTextInputSpans.packRgba(37, 99, 235, 255)
        host.putSpans(20, listOf(Span(0, 5, blue, 0, 700, 0)))
        val s1 = scene(1, "hello", spansId = 20)
        apply(s1)
        val edit = edit(s1)
        val ed = edit.text!!

        fun assertFullBlueSpan(label: String) {
            val fgs = ed.getSpans(0, ed.length, ForegroundColorSpan::class.java)
            assertEquals("$label: expected 1 foreground span", 1, fgs.size)
            assertEquals("$label: start", 0, ed.getSpanStart(fgs[0]))
            assertEquals("$label: end", 5, ed.getSpanEnd(fgs[0]))
            assertEquals("$label: color", NvTextInputSpans.rgbaToArgb(blue), fgs[0].foregroundColor)
        }

        assertFullBlueSpan("initial")

        // 1. Delete last char then re-type it ("hello" -> "hell" -> "hello"): SPAN_EXCLUSIVE_EXCLUSIVE
        //    would leave the span stuck at 0..4 unless editGeneration invalidates the applier skip check.
        ed.delete(4, 5)
        assertEquals("hell", ed.toString())
        ed.insert(4, "o")
        assertEquals("hello", ed.toString())
        assertFullBlueSpan("delete+retype immediately")

        // Even a subsequent scene sync with identical value + spansId keeps the full 0..5 span intact.
        apply(scene(2, "hello", spansId = 20).also { it.dirty = intArrayOf(4) })
        assertFullBlueSpan("after sync")

        // 2. In-place replacement ("hello" -> "hello") where controlled.userEdited returns false:
        //    commit() must re-apply spans even though text equality is unchanged.
        ed.replace(0, 5, "hello")
        assertEquals("hello", ed.toString())
        assertFullBlueSpan("in-place replace")

        // 3. IME batch replacement ("hello" -> "hello" inside beginBatchEdit/endBatchEdit).
        edit.onBeginBatchEdit()
        ed.replace(0, 5, "hello")
        edit.onEndBatchEdit()
        assertEquals("hello", ed.toString())
        assertFullBlueSpan("batch replace")
    }
}
