package io.github.nativeview.modules.textinput;

import io.github.nativeview.host.Key64;
import io.github.nativeview.host.Xxh64;
import io.github.nativeview.modules.textinput.NvTextInputSpans.Span;
import io.github.nativeview.modules.textinput.generated.NvTextInputSpansPolicy;
import io.github.nativeview.modules.textinput.generated.NvTextInputTables.TextInput;

import org.junit.jupiter.api.Test;

import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.Collections;
import java.util.List;

import static org.junit.jupiter.api.Assertions.assertArrayEquals;
import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertNotEquals;
import static org.junit.jupiter.api.Assertions.assertNotNull;
import static org.junit.jupiter.api.Assertions.assertNull;
import static org.junit.jupiter.api.Assertions.assertTrue;

/** Pure-JVM wire codec, policy parity, and UTF-8-to-UTF-16 clamping tests for {@link NvTextInputSpans}. */
final class NvTextInputSpansTest {
    private static byte[] rawWordsWithValidHash(int... words) {
        final byte[] bytes = new byte[words.length * 4];
        final ByteBuffer bb = ByteBuffer.wrap(bytes).order(ByteOrder.LITTLE_ENDIAN);
        for (int i = 0; i < words.length; i++) {
            bb.putInt(i * 4, words[i]);
        }
        if (words.length >= NvTextInputSpans.HEADER_WORDS) {
            final long hash = Xxh64.hash(bytes, 12, bytes.length - 12, TextInput.SPANS_RESOURCE_KIND.value());
            bb.putInt(4, (int) hash);
            bb.putInt(8, (int) (hash >>> 32));
        }
        return bytes;
    }

    @Test
    void policyConstantsAndResourceKindMatchRustSchema() {
        assertEquals(Xxh64.constId("nv.res.text_input_spans"), TextInput.SPANS_RESOURCE_KIND.value());
        assertEquals(NvTextInputSpansPolicy.MAX_TEXT_INPUT_SPANS, NvTextInputSpans.MAX_SPANS);
        assertEquals(2048, NvTextInputSpans.MAX_SPANS);
        assertEquals(NvTextInputSpansPolicy.TEXT_INPUT_SPAN_FLAG_ITALIC, NvTextInputSpans.FLAG_ITALIC);
        assertEquals(NvTextInputSpansPolicy.TEXT_INPUT_SPAN_FLAG_UNDERLINE, NvTextInputSpans.FLAG_UNDERLINE);
        assertEquals(NvTextInputSpansPolicy.TEXT_INPUT_SPAN_FLAG_STRIKETHROUGH, NvTextInputSpans.FLAG_STRIKETHROUGH);
        assertEquals(NvTextInputSpansPolicy.TEXT_INPUT_SPAN_FLAG_MONOSPACE, NvTextInputSpans.FLAG_MONOSPACE);
        assertEquals(0x0F, NvTextInputSpans.KNOWN_FLAGS_MASK);
    }

    @Test
    void wireCodecParityMatchesCanonicalRustWireFormat() {
        // Exact 3-span canonical payload matching packages/modules/text-input/src/tests.rs:
        // span 0: 0..4, bg=rgba(0xAA,0xBB,0xCC,0x40), monospace
        // span 1: 4..10, weight=700, strikethrough
        // span 2: 10..15, color=rgba(0x11,0x22,0x33,0xFF), weight=1000, italic|underline
        final int bg0 = NvTextInputSpans.packRgba(0xAA, 0xBB, 0xCC, 0x40);
        final int fg2 = NvTextInputSpans.packRgba(0x11, 0x22, 0x33, 0xFF);
        final byte[] rustWire = rawWordsWithValidHash(
                3, 0, 0,
                0, 4, 0, bg0, NvTextInputSpans.FLAG_MONOSPACE << 16,
                4, 10, 0, 0, 700 | (NvTextInputSpans.FLAG_STRIKETHROUGH << 16),
                10, 15, fg2, 0, 1000 | ((NvTextInputSpans.FLAG_ITALIC | NvTextInputSpans.FLAG_UNDERLINE) << 16)
        );

        final NvTextInputSpans decoded = NvTextInputSpans.decode(ByteBuffer.wrap(rustWire));
        assertNotNull(decoded);
        assertEquals(3, decoded.size());
        assertFalse(decoded.isEmpty());
        assertNotEquals(0L, decoded.contentHash());

        final Span s0 = decoded.get(0);
        assertEquals(0, s0.startByte);
        assertEquals(4, s0.endByte);
        assertEquals(0, s0.colorRgba);
        assertEquals(bg0, s0.backgroundRgba);
        assertEquals(0x40AABBCC, s0.backgroundArgb());
        assertTrue(s0.isMonospace());
        assertFalse(s0.isItalic());

        final Span s1 = decoded.get(1);
        assertEquals(4, s1.startByte);
        assertEquals(10, s1.endByte);
        assertEquals(700, s1.fontWeight);
        assertTrue(s1.isStrikethrough());

        final Span s2 = decoded.get(2);
        assertEquals(10, s2.startByte);
        assertEquals(15, s2.endByte);
        assertEquals(fg2, s2.colorRgba);
        assertEquals(0xFF112233, s2.colorArgb());
        assertEquals(1000, s2.fontWeight);
        assertTrue(s2.isItalic());
        assertTrue(s2.isUnderline());

        // Canonical encoder with unsorted + overlapping + empty + over-weight inputs produces identical bytes.
        final byte[] encoded = NvTextInputSpans.encode(Arrays.asList(
                new Span(10, 15, fg2, 0, 1200, NvTextInputSpans.FLAG_ITALIC | NvTextInputSpans.FLAG_UNDERLINE | 0x80),
                new Span(5, 5, 0, 0, 0, 0),
                new Span(8, 6, 0, 0, 0, 0),
                new Span(0, 4, 0, bg0, 0, NvTextInputSpans.FLAG_MONOSPACE),
                new Span(2, 6, 0, 0, 0, NvTextInputSpans.FLAG_STRIKETHROUGH),
                new Span(4, 10, 0, 0, 700, NvTextInputSpans.FLAG_STRIKETHROUGH)
        ));
        assertArrayEquals(rustWire, encoded);
        assertEquals(decoded, NvTextInputSpans.decode(encoded));

        // Empty span buffer is valid and has deterministic contentHash.
        final byte[] empty = NvTextInputSpans.encode(Collections.emptyList());
        assertEquals(12, empty.length);
        final NvTextInputSpans decodedEmpty = NvTextInputSpans.decode(empty);
        assertNotNull(decodedEmpty);
        assertTrue(decodedEmpty.isEmpty());
        assertEquals(Xxh64.hash(new byte[0], 0, 0, TextInput.SPANS_RESOURCE_KIND.value()), decodedEmpty.contentHash());
    }

    @Test
    void rejectsMalformedOverlappingOversizedAndTamperedPayloads() {
        assertNull(NvTextInputSpans.decode((byte[]) null));
        assertNull(NvTextInputSpans.decode((ByteBuffer) null));
        assertNull(NvTextInputSpans.decode(new byte[0]));
        assertNull(NvTextInputSpans.decode(new byte[8]));
        assertNull(NvTextInputSpans.decode(new byte[13]));

        final byte[] valid = NvTextInputSpans.encode(Arrays.asList(
                new Span(0, 4, 0xFF0000FF, 0, 700, 0),
                new Span(4, 8, 0, 0, 0, NvTextInputSpans.FLAG_ITALIC)
        ));
        assertNotNull(NvTextInputSpans.decode(valid));

        // Tampered hash.
        final byte[] badHash = valid.clone();
        badHash[4] ^= 1;
        assertNull(NvTextInputSpans.decode(badHash));

        // Truncated payload.
        assertNull(NvTextInputSpans.decode(Arrays.copyOf(valid, valid.length - 4)));

        // Reversed / empty span (start >= end).
        assertNull(NvTextInputSpans.decode(rawWordsWithValidHash(1, 0, 0, 4, 4, 0, 0, 0)));
        assertNull(NvTextInputSpans.decode(rawWordsWithValidHash(1, 0, 0, 5, 4, 0, 0, 0)));

        // Overlapping spans (start < prev_end).
        assertNull(NvTextInputSpans.decode(rawWordsWithValidHash(
                2, 0, 0,
                0, 4, 0, 0, 0,
                3, 8, 0, 0, 0
        )));

        // Unsorted spans.
        assertNull(NvTextInputSpans.decode(rawWordsWithValidHash(
                2, 0, 0,
                4, 8, 0, 0, 0,
                0, 4, 0, 0, 0
        )));

        // Font weight > 1000.
        assertNull(NvTextInputSpans.decode(rawWordsWithValidHash(1, 0, 0, 0, 4, 0, 0, 1001)));

        // Unknown flag bit (bit 4).
        assertNull(NvTextInputSpans.decode(rawWordsWithValidHash(1, 0, 0, 0, 4, 0, 0, (1 << 4) << 16)));

        // Count > MAX_SPANS (2049).
        final int overCount = NvTextInputSpans.MAX_SPANS + 1;
        final int[] overWords = new int[NvTextInputSpans.HEADER_WORDS + overCount * NvTextInputSpans.ENTRY_WORDS];
        overWords[0] = overCount;
        for (int i = 0; i < overCount; i++) {
            final int base = NvTextInputSpans.HEADER_WORDS + i * NvTextInputSpans.ENTRY_WORDS;
            overWords[base] = i * 2;
            overWords[base + 1] = i * 2 + 1;
        }
        assertNull(NvTextInputSpans.decode(rawWordsWithValidHash(overWords)));
    }

    @Test
    void decodesByteBuffersWithBoundsValidationAndZeroCopyHeapOffset() {
        final int blue = NvTextInputSpans.packRgba(37, 99, 235, 255);
        final byte[] payload = NvTextInputSpans.encode(Collections.singletonList(
                new Span(0, 5, blue, 0, 700, NvTextInputSpans.FLAG_ITALIC)
        ));
        final NvTextInputSpans expected = NvTextInputSpans.decode(payload);
        assertNotNull(expected);

        // Oversized ByteBuffer (heap + direct) rejected before allocating, without mutating position.
        final ByteBuffer oversizedHeap = ByteBuffer.allocate(NvTextInputSpans.MAX_BYTES + 4);
        oversizedHeap.position(0);
        assertNull(NvTextInputSpans.decode(oversizedHeap));
        assertEquals(0, oversizedHeap.position());

        final ByteBuffer oversizedDirect = ByteBuffer.allocateDirect(NvTextInputSpans.MAX_BYTES + 4);
        oversizedDirect.position(0);
        assertNull(NvTextInputSpans.decode(oversizedDirect));
        assertEquals(0, oversizedDirect.position());

        // Too-short and misaligned ByteBuffers rejected without mutating position.
        final ByteBuffer shortBuf = ByteBuffer.wrap(new byte[8]);
        assertNull(NvTextInputSpans.decode(shortBuf));
        assertEquals(0, shortBuf.position());

        final ByteBuffer misalignedBuf = ByteBuffer.wrap(new byte[13]);
        assertNull(NvTextInputSpans.decode(misalignedBuf));
        assertEquals(0, misalignedBuf.position());

        // Heap-backed ByteBuffer with non-zero arrayOffset (via slice) AND non-zero position + trailing garbage.
        final byte[] backing = new byte[11 + payload.length + 7];
        Arrays.fill(backing, (byte) 0x5A);
        System.arraycopy(payload, 0, backing, 11, payload.length);
        final ByteBuffer base = ByteBuffer.wrap(backing);
        base.position(5);
        final ByteBuffer sliced = base.slice(); // arrayOffset == 5
        assertTrue(sliced.hasArray());
        assertEquals(5, sliced.arrayOffset());
        sliced.position(6); // payload starts at arrayOffset(5) + position(6) == 11
        sliced.limit(6 + payload.length);
        assertEquals(expected, NvTextInputSpans.decode(sliced));
        assertEquals(6, sliced.position());

        // Direct ByteBuffer with non-zero position decodes via non-array fallback without mutating position.
        final ByteBuffer direct = ByteBuffer.allocateDirect(4 + payload.length + 4);
        direct.position(4);
        direct.put(payload);
        direct.position(4);
        direct.limit(4 + payload.length);
        assertFalse(direct.hasArray());
        assertEquals(expected, NvTextInputSpans.decode(direct));
        assertEquals(4, direct.position());

        // Read-only heap ByteBuffer (hasArray() == false) decodes cleanly without throwing.
        final ByteBuffer readOnly = sliced.asReadOnlyBuffer();
        assertFalse(readOnly.hasArray());
        assertEquals(expected, NvTextInputSpans.decode(readOnly));
        assertEquals(6, readOnly.position());
    }

    @Test
    void clampsUtf8ByteRangesToUtf16SafelyAcrossScriptsAndEmoji() {
        // ASCII
        assertArrayEquals(new int[] { 0, 5 }, NvTextInputSpans.clampUtf8ToUtf16Range("hello world", 0, 5));
        assertArrayEquals(new int[] { 6, 11 }, NvTextInputSpans.clampUtf8ToUtf16Range("hello world", 6, 999));
        assertNull(NvTextInputSpans.clampUtf8ToUtf16Range("", 0, 4));
        assertNull(NvTextInputSpans.clampUtf8ToUtf16Range("abc", 5, 5));

        // Accented Latin (2-byte UTF-8, 1 UTF-16 char): "café!" -> c(0), a(1), f(2), é(3..5), !(5..6)
        assertArrayEquals(new int[] { 3, 4 }, NvTextInputSpans.clampUtf8ToUtf16Range("café!", 3, 5));
        assertNull(NvTextInputSpans.clampUtf8ToUtf16Range("café!", 4, 5));
        assertArrayEquals(new int[] { 4, 5 }, NvTextInputSpans.clampUtf8ToUtf16Range("café!", 4, 6));

        // Arabic (2-byte UTF-8 per letter): "سلام" (4 UTF-16 chars, 8 UTF-8 bytes)
        assertArrayEquals(new int[] { 1, 3 }, NvTextInputSpans.clampUtf8ToUtf16Range("سلام", 2, 6));

        // 4-byte emoji surrogate pair + CJK + ASCII: exact parity with Rust tests.rs
        // "🚀你好a": 🚀 = UTF-8 0..4 (UTF-16 0..2), 你 = 4..7 (2..3), 好 = 7..10 (3..4), a = 10..11 (4..5)
        final String sample = "\uD83D\uDE80\u4F60\u597Da";
        assertArrayEquals(new int[] { 0, 2 }, NvTextInputSpans.clampUtf8ToUtf16Range(sample, 0, 4));
        assertNull(NvTextInputSpans.clampUtf8ToUtf16Range(sample, 1, 3));
        assertArrayEquals(new int[] { 2, 3 }, NvTextInputSpans.clampUtf8ToUtf16Range(sample, 1, 7));
        assertNull(NvTextInputSpans.clampUtf8ToUtf16Range(sample, 5, 9));
        assertArrayEquals(new int[] { 3, 5 }, NvTextInputSpans.clampUtf8ToUtf16Range(sample, 7, 999));
        assertNull(NvTextInputSpans.clampUtf8ToUtf16Range(sample, 99, 120));

        // Single-pass forEachClamped must match clampUtf8ToUtf16Range identically even with mid-emoji spans.
        final byte[] encoded = NvTextInputSpans.encode(Arrays.asList(
                new Span(0, 2, 0xFF0000FF, 0, 0, 0),    // mid-emoji -> empty
                new Span(2, 3, 0xFF00FF00, 0, 0, 0),    // mid-emoji -> empty
                new Span(3, 7, 0xFFFF0000, 0, 0, 0),    // rounds start up to 4 -> "你" (2..3)
                new Span(7, 999, 0xFF112233, 0, 0, 0)   // "好a" (3..5)
        ));
        final NvTextInputSpans spans = NvTextInputSpans.decode(encoded);
        assertNotNull(spans);
        final List<int[]> visited = new ArrayList<>();
        spans.forEachClamped(sample, (span, s, e) -> visited.add(new int[] { s, e }));
        assertEquals(2, visited.size());
        assertArrayEquals(new int[] { 2, 3 }, visited.get(0));
        assertArrayEquals(new int[] { 3, 5 }, visited.get(1));
    }

    @Test
    void zeroAlphaRgbaIsTreatedAsInheritedAndNoStyle() {
        final Span zeroAlpha = new Span(0, 4, 0x00112233, 0x00445566, 0, 0);
        assertFalse(zeroAlpha.hasColor());
        assertFalse(zeroAlpha.hasBackground());
        assertFalse(zeroAlpha.hasStyle());
        assertEquals(0, zeroAlpha.colorArgb());
        assertEquals(0, zeroAlpha.backgroundArgb());

        final Span visible = new Span(0, 4, 0x01112233, 0x80445566, 0, 0);
        assertTrue(visible.hasColor());
        assertTrue(visible.hasBackground());
        assertTrue(visible.hasStyle());
        assertNotEquals(0, visible.colorArgb());
        assertNotEquals(0, visible.backgroundArgb());
    }
}
