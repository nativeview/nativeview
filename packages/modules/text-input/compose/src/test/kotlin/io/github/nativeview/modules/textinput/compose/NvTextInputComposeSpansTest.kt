package io.github.nativeview.modules.textinput.compose

import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.OffsetMapping
import androidx.compose.ui.text.style.TextDecoration
import io.github.nativeview.android.TestScene
import io.github.nativeview.compose.NvComposeComponentRegistry
import io.github.nativeview.compose.NvResource
import io.github.nativeview.compose.NvResourceLookup
import io.github.nativeview.compose.NvSceneCapture
import io.github.nativeview.compose.NvSceneState
import io.github.nativeview.modules.textinput.NvTextInputSpans
import io.github.nativeview.modules.textinput.NvTextInputSpans.Span
import io.github.nativeview.modules.textinput.generated.NvTextInputTables.TextInput
import io.github.nativeview.modules.textinput.generated.NvTextInputValues.InputKind
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test
import java.nio.ByteBuffer

/** Pure JVM + Compose unit tests for [SpansVisualTransformation] and [NvTextInputComposeComponent] spans capture. */
class NvTextInputComposeSpansTest {
    @Test
    fun spansVisualTransformationAppliesExactStylesClampsEmojiAndPreservesIdentityMapping() {
        val blue = NvTextInputSpans.packRgba(37, 99, 235, 255)
        val bg = NvTextInputSpans.packRgba(226, 232, 240, 255)
        // "🚀你好a": 🚀 = UTF-8 0..4 (u16 0..2), 你 = 4..7 (u16 2..3), 好 = 7..10 (u16 3..4), a = 10..11 (u16 4..5)
        val sample = "\uD83D\uDE80\u4F60\u597Da"
        val encoded = NvTextInputSpans.encode(
            listOf(
                Span(0, 4, blue, 0, 700, NvTextInputSpans.FLAG_ITALIC),
                Span(4, 7, 0, bg, 500, NvTextInputSpans.FLAG_MONOSPACE or NvTextInputSpans.FLAG_UNDERLINE or NvTextInputSpans.FLAG_STRIKETHROUGH),
                Span(8, 9, blue, 0, 0, 0), // mid-codepoint inside '好' -> clamped to empty
                Span(10, 999, 0, 0, 0, NvTextInputSpans.FLAG_STRIKETHROUGH),
            ),
        )
        val spans = NvTextInputSpans.decode(encoded)!!
        val vt = SpansVisualTransformation(spans)

        val baseInput = AnnotatedString(
            text = sample,
            spanStyles = listOf(AnnotatedString.Range(SpanStyle(letterSpacing = androidx.compose.ui.unit.TextUnit.Unspecified), 0, 2)),
        )
        val transformed = vt.filter(baseInput)
        assertSame("OffsetMapping.Identity preserves selection/IME", OffsetMapping.Identity, transformed.offsetMapping)
        assertEquals(sample, transformed.text.text)

        // Original input span + 3 non-empty styled ranges.
        val added = transformed.text.spanStyles.drop(1)
        assertEquals(3, added.size)

        assertEquals(0, added[0].start)
        assertEquals(2, added[0].end)
        assertEquals(Color(NvTextInputSpans.rgbaToArgb(blue)), added[0].item.color)
        assertEquals(Color.Unspecified, added[0].item.background)
        assertEquals(FontWeight(700), added[0].item.fontWeight)
        assertEquals(FontStyle.Italic, added[0].item.fontStyle)
        assertNull(added[0].item.fontFamily)
        assertNull(added[0].item.textDecoration)

        assertEquals(2, added[1].start)
        assertEquals(3, added[1].end)
        assertEquals(Color.Unspecified, added[1].item.color)
        assertEquals(Color(NvTextInputSpans.rgbaToArgb(bg)), added[1].item.background)
        assertEquals(FontWeight(500), added[1].item.fontWeight)
        assertNull(added[1].item.fontStyle)
        assertEquals(FontFamily.Monospace, added[1].item.fontFamily)
        assertEquals(
            TextDecoration.combine(listOf(TextDecoration.Underline, TextDecoration.LineThrough)),
            added[1].item.textDecoration,
        )

        assertEquals(4, added[2].start)
        assertEquals(5, added[2].end)
        assertEquals(TextDecoration.LineThrough, added[2].item.textDecoration)

        // Empty text returns input unchanged with Identity mapping.
        val emptyTransformed = vt.filter(AnnotatedString(""))
        assertEquals("", emptyTransformed.text.text)
        assertTrue(emptyTransformed.text.spanStyles.isEmpty())
        assertSame(OffsetMapping.Identity, emptyTransformed.offsetMapping)

        // Equality & hashCode delegate cleanly to NvTextInputSpans.
        assertEquals(vt, SpansVisualTransformation(NvTextInputSpans.decode(encoded)!!))
        assertEquals(vt.hashCode(), SpansVisualTransformation(NvTextInputSpans.decode(encoded)!!).hashCode())
    }

    @Test
    fun composeCaptureDecodesReusesAndStrictlySuppressesSpansOnPasswords() {
        val blue = NvTextInputSpans.packRgba(37, 99, 235, 255)
        val payload = NvTextInputSpans.encode(listOf(Span(0, 6, blue, 0, 700, NvTextInputSpans.FLAG_UNDERLINE)))
        var lookupCount = 0
        val lookup = NvResourceLookup { id ->
            if (id == 42) {
                lookupCount++
                NvResource(TextInput.SPANS_RESOURCE_KIND, ByteBuffer.wrap(payload))
            } else {
                null
            }
        }
        val registry = NvComposeComponentRegistry().register(NvTextInputComposeComponent())
        val state = NvSceneState()

        fun buildScene(frameId: Long, secure: Boolean = false, kind: Int = InputKind.TEXT, spansId: Int = 42): TestScene {
            val s = TestScene(frameId = frameId)
                .node(2, 1, 0f, 0f, 300f, 400f)
                .node(3, 2, 10f, 10f, 200f, 40f)
            val inp = s.table(TextInput.KEY, TextInput.WORDS)
            s.set(inp, 3, TextInput.VALUE, "secret")
            if (spansId != 0) s.set(inp, 3, TextInput.SPANS, spansId)
            if (secure) s.set(inp, 3, TextInput.SECURE, 1)
            if (kind != InputKind.TEXT) s.set(inp, 3, TextInput.INPUT_KIND, kind)
            return s
        }

        // 1. Plaintext input captures and decodes spans.
        val s1 = buildScene(1)
        NvSceneCapture.capture(s1.reader(), lookup, state, registry)
        val snap1 = state[s1.id(3)]!!.component as NvTextInputSnapshot
        assertNotNull(snap1.spans)
        assertEquals(1, snap1.spans!!.size())
        assertEquals(1, lookupCount)

        // 2. Delta frame with unchanged resource id reuses decoded spans without re-reading bytes.
        val s2 = buildScene(2).also { it.dirty = intArrayOf(3) }
        NvSceneCapture.capture(s2.reader(), lookup, state, registry)
        val snap2 = state[s2.id(3)]!!.component as NvTextInputSnapshot
        assertSame(snap1.spans, snap2.spans)
        assertEquals(1, lookupCount)

        // 3. secure=true strictly suppresses spans.
        val s3 = buildScene(3, secure = true).also { it.dirty = intArrayOf(3) }
        NvSceneCapture.capture(s3.reader(), lookup, state, registry)
        val snap3 = state[s3.id(3)]!!.component as NvTextInputSnapshot
        assertNull("secure=true must suppress spans", snap3.spans)
        assertEquals(0, snap3.spansResId)

        // 4. InputKind.PASSWORD (with secure=false) strictly suppresses spans.
        val s4 = buildScene(4, secure = false, kind = InputKind.PASSWORD).also { it.dirty = intArrayOf(3) }
        NvSceneCapture.capture(s4.reader(), lookup, state, registry)
        val snap4 = state[s4.id(3)]!!.component as NvTextInputSnapshot
        assertNull("InputKind.PASSWORD must suppress spans", snap4.spans)
        assertEquals(0, snap4.spansResId)
        assertEquals(0, snap4.resourceId)
    }

    @Test
    fun inPlaceDirtyResourceRecapturesCleanTextInputNode() {
        val blue = NvTextInputSpans.packRgba(37, 99, 235, 255)
        val green = NvTextInputSpans.packRgba(22, 163, 74, 255)
        var currentPayload = NvTextInputSpans.encode(listOf(Span(0, 5, blue, 0, 700, 0)))
        var lookupCount = 0
        val lookup = NvResourceLookup { id ->
            if (id == 42) {
                lookupCount++
                NvResource(TextInput.SPANS_RESOURCE_KIND, ByteBuffer.wrap(currentPayload))
            } else {
                null
            }
        }
        val registry = NvComposeComponentRegistry().register(NvTextInputComposeComponent())
        val state = NvSceneState()

        fun buildScene(frameId: Long): TestScene {
            val s = TestScene(frameId = frameId)
                .node(2, 1, 0f, 0f, 300f, 400f)
                .node(3, 2, 10f, 10f, 200f, 40f)
            val inp = s.table(TextInput.KEY, TextInput.WORDS)
            s.set(inp, 3, TextInput.VALUE, "hello")
            s.set(inp, 3, TextInput.SPANS, 42)
            return s
        }

        // Frame 1: initial capture registers resourceId = 42 with NvSceneState.
        val s1 = buildScene(1)
        NvSceneCapture.capture(s1.reader(), lookup, state, registry)
        val snap1 = state[s1.id(3)]!!.component as NvTextInputSnapshot
        assertEquals(42, snap1.resourceId)
        assertEquals(blue, snap1.spans!!.get(0).colorRgba)
        assertEquals(1, lookupCount)

        // Frame 2: resource 42 mutated in place with dirtyResources = [42] and empty dirty node list.
        currentPayload = NvTextInputSpans.encode(listOf(Span(0, 5, green, 0, 0, NvTextInputSpans.FLAG_ITALIC)))
        val s2 = buildScene(2).also {
            it.dirty = intArrayOf()
            it.dirtyResources.add(42)
        }
        NvSceneCapture.capture(s2.reader(), lookup, state, registry)
        val snap2 = state[s2.id(3)]!!.component as NvTextInputSnapshot
        assertEquals("clean node must re-capture when its resourceId is dirty", 2, lookupCount)
        assertEquals(42, snap2.resourceId)
        assertEquals(green, snap2.spans!!.get(0).colorRgba)
        assertTrue(snap2.spans!!.get(0).isItalic())

        // Frame 3: clean node and clean resource reuses snapshot without re-decoding.
        val s3 = buildScene(3).also { it.dirty = intArrayOf() }
        NvSceneCapture.capture(s3.reader(), lookup, state, registry)
        val snap3 = state[s3.id(3)]!!.component as NvTextInputSnapshot
        assertEquals(2, lookupCount)
        assertSame(snap2.spans, snap3.spans)
    }
}
