package io.github.nativeview.host;

import io.github.nativeview.host.generated.EventRingVectors;
import io.github.nativeview.host.generated.NvAbi;
import io.github.nativeview.host.generated.NvTables;
import java.nio.BufferOverflowException;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;

/** {@link EventRingWriter} / {@link EventRingReader} ({@code NV0V} v2) tests. */
final class EventRingTest {
    private EventRingTest() {}

    static void run(Check c) {
        goldenLayoutAndRead(c);
        copyAndTruncate(c);
        overflowAndValidation(c);
        readerRejects(c);
        steadyState(c);
        tableEventRoundTrip(c);
        directSlabsAndViews(c);
        scrollSnapRoundTrip(c);
        androidKeys(c);
        pasteAndVisibilityWireParity(c);
    }

    private static int node(int i) {
        return (1 << SceneReader.INDEX_BITS) | i;
    }

    /** Writes {@code golden_events()} (codegen abi/java_host.rs) and compares byte-for-byte. */
    static EventRingWriter golden(EventRingWriter w) {
        final int mods = NvAbi.EVENT_FLAG_MOD_META | NvAbi.EVENT_FLAG_MOD_SHIFT;
        w.focus(node(1), 10L)
                .press(node(2), 11L, 1.5f, -2.0f)
                .scroll(node(3), 12L, 0.0f, 30.0f, 300.0f, 900.0f)
                .tableEventText(EventRingVectors.TABLE, 0, node(4), 13L, 0, 0, 0, 0, 0, 0, 0, "h\u00e9\ud83d\ude80")
                .tableEventText(EventRingVectors.TABLE, 3, node(4), 14L, 0, 0, 0, 0, 0, 0, 0, "\u3042")
                .layout(node(5), 15L, 1.0f, 2.0f, 3.0f, 4.0f)
                .custom(node(6), 16L, "submit", new byte[] {9, 8, 7})
                .keyDown(node(7), 17L, "\u00e9", "KeyE", mods | NvAbi.EVENT_FLAG_COMPOSING, 69)
                .keyUp(node(7), 18L, "MediaTrackPrevious", "MediaTrackPrevious", NvAbi.EVENT_FLAG_MOD_REPEAT, 177)
                .pointer(NvAbi.INTERACTION_EVENT_POINTER_DOWN, node(8), 19L, 3.0f, 4.0f, 2,
                        NvAbi.EVENT_FLAG_CAPTURE | EventRingWriter.pointerButtonFlag(1))
                .wheel(node(9), 20L, 0.0f, -12.5f, NvAbi.EVENT_FLAG_MOD_CTRL)
                .tableEvent(EventRingVectors.TABLE, 3, node(10), 21L, 0, 1, 2, 3, 4, 5, 6, new byte[] {1, 2})
                .custom(node(11), 22L, "close", null, NvAbi.EVENT_FLAG_NO_BUBBLE | NvAbi.EVENT_FLAG_UTF8_BYTES)
                .pointer(NvAbi.INTERACTION_EVENT_POINTER_UP, node(12), 23L, 5.0f, 6.0f, 3, 0, NvAbi.POINTER_TYPE_TOUCH, true, 0)
                .pointerRaw(NvAbi.INTERACTION_EVENT_POINTER_MOVE, 24L, 7.0f, 8.0f, 4, 1, NvAbi.POINTER_TYPE_PEN,
                        NvAbi.EVENT_FLAG_MOD_ALT | NvAbi.EVENT_FLAG_POINTER_EXT, new float[] {0.5f, 0f, 30f, 0f, 90f, 4f, 6f});
        w.magnifyRaw(25L, 9.0f, 10.0f, 1.25f, NvAbi.TRACKPAD_PHASE_BEGAN, NvAbi.EVENT_FLAG_MOD_CTRL | NvAbi.EVENT_FLAG_UTF8_BYTES);
        w.rotateRaw(26L, 9.0f, 10.0f, -0.5f, NvAbi.TRACKPAD_PHASE_ENDED, 0);
        return w;
    }

    static void goldenLayoutAndRead(Check c) {
        final EventRingWriter w = golden(new EventRingWriter(ByteBuffer.allocateDirect(2048), EventRingVectors.SURFACE));
        final byte[] expected = EventRingVectors.frame();
        c.eq(w.count(), 17, "golden count");
        c.eq(w.length(), expected.length, "golden length");
        final byte[] actual = new byte[w.length()];
        final ByteBuffer b = w.buffer().duplicate();
        ((java.nio.Buffer) b).flip();
        b.get(actual);
        int mismatch = -1;
        for (int i = 0; i < expected.length && mismatch < 0; i++) {
            if (expected[i] != actual[i]) mismatch = i;
        }
        c.eq(mismatch, -1, "first byte differing from Rust golden NV0V v2 frame");
        c.that(java.util.Arrays.equals(expected, actual), "NV0V v2 frame equals nativeview_abi::EventBatchBuf::to_wire_bytes");

        // Decode the golden frame with EventRingReader and check all 17 events.
        final EventRingReader r = new EventRingReader().attach(expected);
        c.eq(r.count(), 17, "reader count");
        c.eq(r.arenaLength(), 66 + NvAbi.POINTER_EXT_SIZE, "reader arena length");
        c.that(r.table(0).equals(NvAbi.TABLE_INTERACTION) && r.event(0) == NvAbi.INTERACTION_EVENT_FOCUS && r.timestamp(0) == 10L, "focus");
        c.that(r.payloadF32(1, 0) == 1.5f && r.payloadF32(1, 1) == -2.0f && r.surface(1) == EventRingVectors.SURFACE, "press");
        c.that(r.table(2).equals(NvAbi.TABLE_SCROLL) && r.payloadF32(2, 3) == 900.0f, "scroll");
        c.eq(r.text(3), "h\u00e9\ud83d\ude80", "text change utf8");
        c.eq(r.text(4), "\u3042", "composition update utf8");
        c.that(r.table(5).equals(NvAbi.TABLE_LAYOUT) && r.payloadF32(5, 2) == 3.0f && r.payloadF32(5, 3) == 4.0f, "layout");
        c.eq(r.customName(6), "submit", "custom name");
        c.that(r.bubbles(6), "default custom event bubbles");
        c.that(java.util.Arrays.equals(r.customData(6), new byte[] {9, 8, 7}), "custom data");
        c.eq(r.key(7), "\u00e9", "inline key");
        c.eq(r.code(7), "KeyE", "inline key code");
        c.eq(r.text(7), "", "inline key physical code never leaks as text()");
        c.eq(r.payloadU32(7, 0), 69, "inline keyCode");
        c.eq(r.key(8), "MediaTrackPrevious", "split key");
        c.eq(r.code(8), "MediaTrackPrevious", "split code");
        c.eq(r.payloadU32(8, 0), 177, "split keyCode");
        c.that(r.event(9) == NvAbi.INTERACTION_EVENT_POINTER_DOWN && r.payloadU32(9, 2) == 2
                && r.pointerButtons(9) == 0 && r.pointerType(9) == 0
                && (r.flags(9) & NvAbi.EVENT_FLAG_CAPTURE) != 0, "pointer");
        c.that(r.event(10) == NvAbi.INTERACTION_EVENT_WHEEL && r.payloadF32(10, 1) == -12.5f
                && (r.flags(10) & NvAbi.EVENT_FLAG_MOD_CTRL) != 0, "wheel");
        c.that(r.tableBits(11) == EventRingVectors.TABLE && r.event(11) == 3 && r.payloadU32(11, 5) == 6
                && java.util.Arrays.equals(r.bytes(11), new byte[] {1, 2}), "module table event");
        c.that("close".equals(r.customName(12)) && r.customData(12).length == 0 && !r.bubbles(12)
                && r.flags(12) == (NvAbi.EVENT_FLAG_NO_BUBBLE | NvAbi.EVENT_FLAG_CUSTOM_NAMED), "non-bubbling custom event");
        c.that(r.isPrimary(13) && !r.isRawPointer(13) && r.pointerType(13) == NvAbi.POINTER_TYPE_TOUCH, "primary touch pointer");
        final ByteBuffer ext = ByteBuffer.wrap(r.bytes(14)).order(ByteOrder.LITTLE_ENDIAN);
        c.that(r.isRawPointer(14) && !r.isPrimary(14) && r.node(14) == 0 && r.pointerButtons(14) == 1
                && (r.flags(14) & NvAbi.EVENT_FLAG_POINTER_EXT) != 0 && ext.getFloat(0) == 0.5f && ext.getFloat(16) == 90f,
                "raw pen sample with NvPointerExt");
        c.that(r.isRawPointer(15) && r.event(15) == NvAbi.INTERACTION_EVENT_MAGNIFY && r.node(15) == 0
                && r.payloadF32(15, 2) == 1.25f && r.payloadU32(15, 3) == NvAbi.TRACKPAD_PHASE_BEGAN
                && r.flags(15) == (NvAbi.EVENT_FLAG_MOD_CTRL | NvAbi.EVENT_FLAG_RAW_POINTER), "raw trackpad magnify, modifiers only");
        c.that(r.isRawPointer(16) && r.event(16) == NvAbi.INTERACTION_EVENT_ROTATE && r.payloadF32(16, 2) == -0.5f
                && r.payloadU32(16, 3) == NvAbi.TRACKPAD_PHASE_ENDED, "raw trackpad rotate");
        final EventRingWriter bad = new EventRingWriter(ByteBuffer.allocate(256), 1);
        c.that(!bad.magnifyRaw(1L, 0f, 0f, 0f, NvAbi.TRACKPAD_PHASE_BEGAN, 0)
                && !bad.magnifyRaw(1L, 0f, 0f, -1f, NvAbi.TRACKPAD_PHASE_BEGAN, 0)
                && !bad.rotateRaw(1L, Float.NaN, 0f, 0.1f, NvAbi.TRACKPAD_PHASE_BEGAN, 0)
                && !bad.rotateRaw(1L, 0f, 0f, Float.POSITIVE_INFINITY, NvAbi.TRACKPAD_PHASE_BEGAN, 0)
                && !bad.rotateRaw(1L, 0f, 0f, 0.1f, 4, 0)
                && !bad.trackpadRaw(NvAbi.INTERACTION_EVENT_WHEEL, 1L, 0f, 0f, 1f, 0, 0)
                && bad.count() == 0, "invalid trackpad samples are dropped");

        // Null / empty arena payloads produce RawEventBytes {0, 0}.
        w.tableEvent(EventRingVectors.TABLE, 4, node(10), 23L, NvAbi.EVENT_FLAG_UTF8_BYTES | NvAbi.EVENT_FLAG_CUSTOM_NAMED, 0, 0, 0, 0, 0, 0, null);
        c.eq(w.length(), expected.length + EventRingWriter.EVENT_SIZE, "null table payload adds only 64 bytes");
        r.attach(w.buffer(), w.length());
        c.that(r.bytesOffset(17) == 0 && r.bytesLen(17) == 0 && r.flags(17) == 0, "internal framing flags stripped & empty bytes = (0,0)");
        // Pointer buttons + pointerType packed into payload[3] round-trip.
        w.reset().pointer(NvAbi.INTERACTION_EVENT_POINTER_MOVE, node(8), 24L, 12.5f, 34.5f, 7, 5, 2,
                NvAbi.EVENT_FLAG_CAPTURE | EventRingWriter.pointerButtonFlag(2));
        r.attach(w.buffer(), w.length());
        c.that(r.count() == 1 && r.event(0) == NvAbi.INTERACTION_EVENT_POINTER_MOVE
                && r.payloadU32(0, 2) == 7 && r.pointerButtons(0) == 5 && r.pointerType(0) == 2,
                "pointer buttons & pointerType payload[3] round-trip");
        // Scrub samples name a node or, without one, a host-owned row in payload[4].
        w.reset().pointerScrub(NvAbi.INTERACTION_EVENT_POINTER_MOVE, 25L, 1f, 2f, 4, NvAbi.POINTER_TYPE_TOUCH, node(8), 9);
        w.pointerScrub(NvAbi.INTERACTION_EVENT_POINTER_UP, 26L, 1f, 2f, 4, NvAbi.POINTER_TYPE_TOUCH, 0, 9);
        r.attach(w.buffer(), w.length());
        c.that(r.flags(0) == NvAbi.EVENT_FLAG_SCRUB && r.node(0) == node(8) && r.payloadU32(0, 4) == 0
                && r.node(1) == 0 && r.payloadU32(1, 4) == 9, "scrub sample targets");
        w.reset();
        c.that(w.count() == 0 && w.arenaLength() == 0 && w.length() == EventRingWriter.HEADER_SIZE, "reset");
        r.attach(w.buffer(), w.length());
        c.eq(r.count(), 0, "empty NV0V v2 frame is valid");

        // Verify direct ByteBuffer (copyView reuse + detach reset) and sliced heap ByteBuffer
        // (non-zero arrayOffset fast path) both decode strings and raw bytes identically.
        final EventRingReader directR = new EventRingReader();
        final ByteBuffer directBuf = ByteBuffer.allocateDirect(expected.length + 16);
        ((java.nio.Buffer) directBuf).position(8);
        directBuf.put(expected);
        ((java.nio.Buffer) directBuf).flip();
        directR.attach(directBuf, 8, expected.length);
        c.eq(directR.text(3), "h\u00e9\ud83d\ude80", "direct buffer utf8 1");
        c.eq(directR.text(4), "\u3042", "direct buffer utf8 2 (reuses copyView)");
        c.that(java.util.Arrays.equals(directR.customData(6), new byte[] {9, 8, 7}), "direct buffer customData");
        directR.detach();
        final byte[] padded = new byte[expected.length + 12];
        System.arraycopy(expected, 0, padded, 5, expected.length);
        final ByteBuffer slicedHeap = ByteBuffer.wrap(padded, 5, expected.length).slice();
        directR.attach(slicedHeap, expected.length);
        c.eq(directR.text(3), "h\u00e9\ud83d\ude80", "sliced heap buffer utf8 (arrayOffset > 0)");
        c.that(java.util.Arrays.equals(directR.customData(6), new byte[] {9, 8, 7}), "sliced heap buffer customData");
    }

    static void copyAndTruncate(Check c) {
        final EventRingWriter w = new EventRingWriter(ByteBuffer.allocate(512), 7);
        w.press(1, 10L, 1f, 2f);
        final int count = w.count();
        final int arena = w.arenaLength();
        w.tableEventText(EventRingVectors.TABLE, 0, 2, 11L, 0, 0, 0, 0, 0, 0, 0, "abc").focus(3, 12L);
        w.truncate(count, arena);
        c.that(w.count() == 1 && w.arenaLength() == 0 && w.length() == EventRingWriter.HEADER_SIZE + EventRingWriter.EVENT_SIZE,
                "truncate rolls back");
        c.throwsA(IllegalArgumentException.class, () -> w.truncate(2, arena), "truncate past count");
        c.throwsA(IllegalArgumentException.class, () -> w.truncate(0, 1), "truncate past arena");
        final EventRingWriter bigger = w.copyTo(ByteBuffer.allocateDirect(1024));
        bigger.tableEventText(EventRingVectors.TABLE, 1, 4, 13L, 0, 0, 0, 0, 0, 0, 0, "go");
        final EventRingReader r = new EventRingReader().attach(bigger.buffer(), bigger.length());
        c.that(r.count() == 2 && r.event(0) == NvAbi.INTERACTION_EVENT_PRESS && "go".equals(r.text(1)), "copyTo preserves batch");
    }

    static void overflowAndValidation(Check c) {
        c.throwsA(IllegalArgumentException.class, () -> new EventRingWriter(ByteBuffer.allocate(13), 1), "buffer shorter than header");
        final EventRingWriter w = new EventRingWriter(ByteBuffer.allocate(EventRingWriter.HEADER_SIZE + 2 * EventRingWriter.EVENT_SIZE + 4), 1);
        w.press(1, 0L, 0f, 0f);
        final int len = w.length();
        c.throwsA(BufferOverflowException.class, () -> w.tableEventText(EventRingVectors.TABLE, 0, 2, 0L, 0, 0, 0, 0, 0, 0, 0, "too long for ring"), "arena overflow");
        c.throwsA(BinCodecException.class, () -> w.custom(2, 0L, "\ud800", null), "lone surrogate");
        c.that(w.count() == 1 && w.arenaLength() == 0 && w.length() == len, "failed writes leave batch intact");
        // Inline key boundary: 16 bytes inline vs 17 bytes split.
        final EventRingWriter k = new EventRingWriter(ByteBuffer.allocate(512), 1);
        k.keyDown(1, 1L, "0123456789abcdef", "", 0, 1);
        k.keyDown(1, 2L, "0123456789abcdefg", "Code", 0, 2);
        final EventRingReader r = new EventRingReader().attach(k.buffer(), k.length());
        c.that((r.flags(0) & NvAbi.EVENT_FLAG_INLINE_KEY_UTF8) != 0 && (r.flags(0) & NvAbi.EVENT_FLAG_UTF8_BYTES) == 0
                && "0123456789abcdef".equals(r.key(0)) && r.code(0).isEmpty(), "16 B inline key without code");
        c.that((r.flags(1) & NvAbi.EVENT_FLAG_KEY_SPLIT_BYTES) != 0
                && "0123456789abcdefg".equals(r.key(1)) && "Code".equals(r.code(1)), "17 B split key");
    }

    static void readerRejects(Check c) {
        final byte[] valid = EventRingVectors.frame();
        final EventRingReader r = new EventRingReader();
        c.binError(BinCodecException.Kind.TRUNCATED, () -> r.attach(new byte[13]), "short header");
        final byte[] badMagic = valid.clone();
        badMagic[0] = 'X';
        c.binError(BinCodecException.Kind.INVALID_TAG, () -> r.attach(badMagic), "bad magic");
        final byte[] v1 = valid.clone();
        v1[4] = 1;
        c.binError(BinCodecException.Kind.INVALID_TAG, () -> r.attach(v1), "v1 rejected");
        c.binError(BinCodecException.Kind.TRAILING_BYTES,
                () -> r.attach(java.util.Arrays.copyOf(valid, valid.length + 1)), "trailing byte");
        c.binError(BinCodecException.Kind.TRUNCATED,
                () -> r.attach(java.util.Arrays.copyOf(valid, valid.length - 1)), "truncated arena");

        // Single-event mutations for ingress validation parity with Rust validate_one_event.
        final EventRingWriter single = new EventRingWriter(ByteBuffer.allocate(256), 1)
                .tableEventText(EventRingVectors.TABLE, 0, 1, 0L, 0, 0, 0, 0, 0, 0, 0, "ab");
        final byte[] base = new byte[single.length()];
        final ByteBuffer dup = single.buffer().duplicate();
        ((java.nio.Buffer) dup).flip();
        dup.get(base);

        final byte[] badSpan = base.clone();
        ByteBuffer.wrap(badSpan).order(ByteOrder.LITTLE_ENDIAN).putInt(14 + 56, 2);
        c.binError(BinCodecException.Kind.TRUNCATED, () -> r.attach(badSpan), "span oob");

        final byte[] conflict = base.clone();
        ByteBuffer.wrap(conflict).order(ByteOrder.LITTLE_ENDIAN)
                .putInt(14 + 28, NvAbi.EVENT_FLAG_INLINE_KEY_UTF8 | NvAbi.EVENT_FLAG_KEY_SPLIT_BYTES);
        c.binError(BinCodecException.Kind.INVALID_TAG, () -> r.attach(conflict), "conflicting flags");

        final byte[] badUtf8 = base.clone();
        badUtf8[badUtf8.length - 1] = (byte) 0xFF;
        c.binError(BinCodecException.Kind.INVALID_UTF8, () -> r.attach(badUtf8), "invalid utf8 bytes");

        final byte[] bigInline = base.clone();
        ByteBuffer.wrap(bigInline).order(ByteOrder.LITTLE_ENDIAN)
                .putInt(14 + 28, NvAbi.EVENT_FLAG_INLINE_KEY_UTF8)
                .putInt(14 + 36, 17);
        c.binError(BinCodecException.Kind.TOO_LARGE, () -> r.attach(bigInline), "inline key > 16");

        // Split key cutting through a 2-byte UTF-8 sequence.
        final EventRingWriter split = new EventRingWriter(ByteBuffer.allocate(256), 1)
                .keyDown(1, 0L, "\u00e9\u00e9\u00e9\u00e9\u00e9\u00e9\u00e9\u00e9\u00e9", "X", 0, 1);
        final byte[] badSplit = new byte[split.length()];
        final ByteBuffer sdup = split.buffer().duplicate();
        ((java.nio.Buffer) sdup).flip();
        sdup.get(badSplit);
        ByteBuffer.wrap(badSplit).order(ByteOrder.LITTLE_ENDIAN).putInt(14 + 36, 1);  // mid-codepoint
        c.binError(BinCodecException.Kind.INVALID_UTF8, () -> r.attach(badSplit), "split key mid-utf8 boundary");
        c.eq(r.count(), 0, "failed attach leaves reader detached");

        // Non-canonical index-0 handles (`0x01000000`) canonicalize to `0` on read & write, and
        // `CUSTOM_NAMED | UTF8_BYTES` never leaks through `text()`.
        final EventRingWriter canonW = new EventRingWriter(ByteBuffer.allocate(256), 0x01000000)
                .custom(0x01000000, 1L, "ping", "data".getBytes(java.nio.charset.StandardCharsets.UTF_8));
        final byte[] canonBytes = new byte[canonW.length()];
        final ByteBuffer cdup = canonW.buffer().duplicate();
        ((java.nio.Buffer) cdup).flip();
        cdup.get(canonBytes);
        r.attach(canonBytes);
        c.that(r.surface(0) == 0 && r.node(0) == 0, "EventRingWriter canonicalizes index-0 handles");
        // Patch non-canonical handles & CUSTOM_NAMED | UTF8_BYTES directly onto wire bytes.
        ByteBuffer.wrap(canonBytes).order(ByteOrder.LITTLE_ENDIAN)
                .putInt(14 + NvAbi.EVENT_OFFSET_SURFACE, 0x01000000)
                .putInt(14 + NvAbi.EVENT_OFFSET_NODE, 0x01000000)
                .putInt(14 + NvAbi.EVENT_OFFSET_FLAGS, NvAbi.EVENT_FLAG_CUSTOM_NAMED | NvAbi.EVENT_FLAG_UTF8_BYTES);
        r.attach(canonBytes);
        c.eq(r.surface(0), 0, "EventRingReader canonicalizes surface 0x01000000 -> 0");
        c.eq(r.node(0), 0, "EventRingReader canonicalizes node 0x01000000 -> 0");
        c.eq(r.text(0), "", "CUSTOM_NAMED | UTF8_BYTES never leaks through text()");
        c.eq(r.customName(0), "ping", "customName intact");
        c.that(java.util.Arrays.equals(r.customData(0), "data".getBytes(java.nio.charset.StandardCharsets.UTF_8)), "customData intact");
    }

    static void steadyState(Check c) {
        if (!Alloc.supported()) return;
        final EventRingWriter w = new EventRingWriter(ByteBuffer.allocateDirect(4096), 1);
        final EventRingReader r = new EventRingReader();
        final Runnable frames = () -> {
            for (int i = 0; i < 100; i++) {
                w.reset()
                        .press(1, i, 1f, 2f)
                        .tableEventText(EventRingVectors.TABLE, 0, 1, i, 0, 0, 0, 0, 0, 0, 0, "\u00e9t\u00e9 ok")
                        .keyDown(1, i, "\u00e9", "KeyE", 0, 69)
                        .custom(1, i, "submit", null);
                r.attach(w.buffer(), w.length());
            }
        };
        frames.run();  // warm scratch and JIT
        final long bytes = Alloc.bytes(frames);
        c.eq(bytes, 0, "steady-state NV0V v2 writes + validation allocate nothing");
    }

    static void tableEventRoundTrip(Check c) {
        final Key64 table = Key64.of("nv.test.media");
        final EventRingWriter w = new EventRingWriter(ByteBuffer.allocateDirect(512), 2);
        w.tableEvent(table, 3, node(42), 1234L,
                NvAbi.EVENT_FLAG_MOD_SHIFT | NvAbi.EVENT_FLAG_UTF8_BYTES | NvAbi.EVENT_FLAG_CUSTOM_NAMED,
                11, 22, 33, 44, 55, 66, new byte[] {1, (byte) 0xFF, (byte) 0xFE});
        w.tableEventText(table, 4, node(43), 1235L,
                NvAbi.EVENT_FLAG_NO_BUBBLE | NvAbi.EVENT_FLAG_MOD_CTRL | NvAbi.EVENT_FLAG_CUSTOM_NAMED,
                101, 202, 303, 404, 505, 606, "status: caf\u00e9 \ud83d\ude80");
        w.tableEventText(table, 6, node(45), 1237L,
                NvAbi.EVENT_FLAG_MOD_ALT,
                1, 2, 3, 4, 5, 6, "");

        final EventRingReader r = new EventRingReader().attach(w.buffer(), w.length());
        c.eq(r.count(), 3, "tableEvent round-trip count");
        c.that(r.table(0).equals(table) && r.event(0) == 3 && r.flags(0) == NvAbi.EVENT_FLAG_MOD_SHIFT,
                "tableEvent header and stripped flags");
        c.that(r.payloadU32(0, 0) == 11 && r.payloadU32(0, 1) == 22 && r.payloadU32(0, 2) == 33
                && r.payloadU32(0, 3) == 44 && r.payloadU32(0, 4) == 55 && r.payloadU32(0, 5) == 66,
                "tableEvent 6 payload words");
        c.that(java.util.Arrays.equals(r.bytes(0), new byte[] {1, (byte) 0xFF, (byte) 0xFE}),
                "tableEvent raw bytes");

        final int expectedTextFlags =
                NvAbi.EVENT_FLAG_NO_BUBBLE | NvAbi.EVENT_FLAG_MOD_CTRL | NvAbi.EVENT_FLAG_UTF8_BYTES;
        c.that(r.table(1).equals(table) && r.event(1) == 4 && r.flags(1) == expectedTextFlags && !r.bubbles(1),
                "tableEventText header and flags");
        c.that(r.payloadU32(1, 0) == 101 && r.payloadU32(1, 1) == 202 && r.payloadU32(1, 2) == 303
                && r.payloadU32(1, 3) == 404 && r.payloadU32(1, 4) == 505 && r.payloadU32(1, 5) == 606,
                "tableEventText 6 payload words");
        c.eq(r.text(1), "status: caf\u00e9 \ud83d\ude80", "tableEventText UTF-8 round-trip");

        final int expectedEmptyFlags = NvAbi.EVENT_FLAG_MOD_ALT | NvAbi.EVENT_FLAG_UTF8_BYTES;
        c.that(r.table(2).equals(table) && r.event(2) == 6 && r.flags(2) == expectedEmptyFlags
                && r.bytesLen(2) == 0 && "".equals(r.text(2)),
                "empty-string tableEventText sets UTF8_BYTES, bytesLen==0, text==\"\"");
        c.that(r.payloadU32(2, 0) == 1 && r.payloadU32(2, 1) == 2 && r.payloadU32(2, 2) == 3
                && r.payloadU32(2, 3) == 4 && r.payloadU32(2, 4) == 5 && r.payloadU32(2, 5) == 6,
                "empty-string tableEventText 6 payload words");
        c.throwsA(BinCodecException.class,
                () -> w.tableEventText(table, 5, node(44), 1236L, 0, 0, 0, 0, 0, 0, 0, "\ud800"),
                "tableEventText rejects lone surrogate");
    }

    static void directSlabsAndViews(Check c) {
        final ByteBuffer evBuf = ByteBuffer.allocateDirect(2048);
        final EventRingWriter w = EventRingWriter.forDirectSlabs(evBuf, 64, EventRingVectors.SURFACE);
        c.that(w.isDirectSlabs() && w.eventsByteOffset() == 64 && w.arenaBuffer().isDirect(), "forDirectSlabs metadata");
        golden(w);
        c.eq(w.count(), 17, "directSlabs golden count");
        final EventRingReader r = new EventRingReader().attachSlabs(
                w.eventsBuffer(), w.eventsByteOffset(), w.count(), w.arenaBuffer(), 0, w.arenaLength());
        c.eq(r.count(), 17, "attachSlabs count");
        c.eq(r.text(3), "h\u00e9\ud83d\ude80", "attachSlabs text");
        c.eq(r.customName(6), "submit", "attachSlabs customName");
        c.that(java.util.Arrays.equals(r.customData(6), new byte[] {9, 8, 7}), "attachSlabs customData");
        c.eq(r.key(7), "\u00e9", "attachSlabs inline key");
        c.eq(r.code(7), "KeyE", "attachSlabs inline code");
        c.eq(r.key(8), "MediaTrackPrevious", "attachSlabs split key");
        c.eq(r.code(8), "MediaTrackPrevious", "attachSlabs split code");
        // Zero-copy ByteBuffer views (`bytesView` / `customDataView`) + raw offset/len accessors.
        final ByteBuffer cdv = r.customDataView(6);
        c.that(cdv.isReadOnly() && cdv.order() == ByteOrder.LITTLE_ENDIAN && cdv.remaining() == 3
                && cdv.get(0) == 9 && cdv.get(1) == 8 && cdv.get(2) == 7, "customDataView zero-copy slice");
        c.eq(r.customDataLen(6), 3, "customDataLen");
        c.eq(r.arenaBuffer().get(r.customDataOffset(6)), 9, "customDataOffset direct read");
        final ByteBuffer bv = r.bytesView(11);
        c.that(bv.isReadOnly() && bv.remaining() == 2 && bv.get(0) == 1 && bv.get(1) == 2, "bytesView zero-copy slice");
        c.eq(r.customDataView(12).remaining(), 0, "empty customDataView");
        c.eq(r.bytesView(0).remaining(), 0, "empty bytesView");
        // Direct-buffer position stays untouched after utf8/bytes reads.
        final int evPosBefore = ((java.nio.Buffer) w.eventsBuffer()).position();
        final int arPosBefore = ((java.nio.Buffer) w.arenaBuffer()).position();
        c.eq(r.text(4), "\u3042", "direct utf8 read");
        c.eq(((java.nio.Buffer) w.eventsBuffer()).position(), evPosBefore, "eventsBuffer position preserved");
        c.eq(((java.nio.Buffer) w.arenaBuffer()).position(), arPosBefore, "arenaBuffer position preserved");
        // copyTo preserves split-slab mode.
        final EventRingWriter grown = w.copyTo(ByteBuffer.allocateDirect(4096), 64, true);
        final EventRingReader gr = new EventRingReader().attachSlabs(
                grown.eventsBuffer(), grown.eventsByteOffset(), grown.count(), grown.arenaBuffer(), 0, grown.arenaLength());
        c.eq(gr.count(), 17, "directSlabs copyTo count");
        c.eq(gr.text(3), "h\u00e9\ud83d\ude80", "directSlabs copyTo text");
        // Steady-state 0-byte allocation guard for split-slab write + attach + raw arena read.
        if (Alloc.supported()) {
            final byte[] payload = new byte[] {1, 2, 3, 4};
            final int[] sink = new int[1];
            final Runnable loop = () -> {
                for (int i = 0; i < 100; i++) {
                    w.reset()
                            .press(1, i, 1f, 2f)
                            .tableEventText(EventRingVectors.TABLE, 0, 1, i, 0, 0, 0, 0, 0, 0, 0, "\u00e9t\u00e9 ok")
                            .keyDown(1, i, "\u00e9", "KeyE", 0, 69)
                            .custom(1, i, "submit", payload);
                    r.attachSlabs(w.eventsBuffer(), w.eventsByteOffset(), w.count(), w.arenaBuffer(), 0, w.arenaLength());
                    final int off = r.customDataOffset(3);
                    sink[0] += r.arenaBuffer().get(off) + r.customDataLen(3);
                }
            };
            for (int warm = 0; warm < 50; warm++) loop.run();
            c.eq(Alloc.bytes(loop), 0L, "steady-state direct-slab write + attachSlabs + arena read allocates 0 bytes");
        }
    }

    static void scrollSnapRoundTrip(Check c) {
        final EventRingWriter w = new EventRingWriter(ByteBuffer.allocateDirect(256), 2);
        w.scrollSnap(node(17), 500L, 320.0f, 0.0f, 960.0f, 200.0f, 3);
        w.scrollPrepare(node(17), 501L, 0.0f, 600.0f, 400.0f, 900.0f);
        final EventRingReader r = new EventRingReader().attach(w.buffer(), w.length());
        c.eq(r.count(), 2, "scrollSnap+Prepare count");
        c.that(r.table(0).equals(NvAbi.TABLE_SCROLL) && r.event(0) == NvAbi.SCROLL_EVENT_SNAP
                && r.surface(0) == 2 && r.node(0) == node(17) && r.timestamp(0) == 500L,
                "scrollSnap header");
        c.that(r.payloadF32(0, 0) == 320.0f && r.payloadF32(0, 1) == 0.0f
                && r.payloadF32(0, 2) == 960.0f && r.payloadF32(0, 3) == 200.0f
                && r.payloadU32(0, 4) == 3,
                "scrollSnap xywh+index payload");
        // Item-level ScrollSnap solver: Center + Always barrier, Proximity miss, RTL Start/End flip.
        final ScrollSnap.Item[] cards = new ScrollSnap.Item[] {
                new ScrollSnap.Item(0f, 0f, 200f, 100f, NvTables.Values.ScrollSnapAlign.CENTER, NvTables.Values.ScrollSnapStop.NORMAL, 0),
                new ScrollSnap.Item(220f, 0f, 200f, 100f, NvTables.Values.ScrollSnapAlign.CENTER, NvTables.Values.ScrollSnapStop.ALWAYS, 1),
                new ScrollSnap.Item(440f, 0f, 200f, 100f, NvTables.Values.ScrollSnapAlign.CENTER, NvTables.Values.ScrollSnapStop.NORMAL, 2),
                new ScrollSnap.Item(660f, 0f, 200f, 100f, NvTables.Values.ScrollSnapAlign.CENTER, NvTables.Values.ScrollSnapStop.NORMAL, 3),
        };
        final ScrollSnap.Config mandatoryCfg = new ScrollSnap.Config(
                NvTables.Values.ScrollSnapAxis.X, NvTables.Values.ScrollSnapStrictness.MANDATORY, 0f, 0f, 0f, 0f, false, cards);
        final ScrollSnap.AxisResult alwaysRes = ScrollSnap.resolveAxis(mandatoryCfg, true, 0f, 560f, 1200f, 300f, 0f, 560f, false);
        c.that(alwaysRes != null && alwaysRes.itemIndex == 1 && Math.abs(alwaysRes.offset - 170f) < 0.01f, "ScrollSnap Always stops at card 1");
        final ScrollSnap.Config proxCfg = new ScrollSnap.Config(
                NvTables.Values.ScrollSnapAxis.X, NvTables.Values.ScrollSnapStrictness.PROXIMITY, 0f, 0f, 0f, 0f, false, cards);
        c.that(ScrollSnap.resolveAxis(proxCfg, true, 280f, 280f, 0f, 300f, 0f, 560f, false) == null, "ScrollSnap Proximity misses midpoint");
        final float rtlOff = ScrollSnap.itemSnapOffset(200f, 100f, NvTables.Values.ScrollSnapAlign.START, 300f, 0f, 500f, 0f, 20f, true);
        c.that(Math.abs(rtlOff - 20f) < 0.01f, "ScrollSnap RTL Start aligns item end with snapport end");
        c.that(r.table(1).equals(NvAbi.TABLE_SCROLL) && r.event(1) == NvAbi.SCROLL_EVENT_PREPARE
                && r.surface(1) == 2 && r.node(1) == node(17) && r.timestamp(1) == 501L,
                "scrollPrepare header");
        c.that(r.payloadF32(1, 0) == 0.0f && r.payloadF32(1, 1) == 600.0f
                && r.payloadF32(1, 2) == 400.0f && r.payloadF32(1, 3) == 900.0f,
                "scrollPrepare xywh payload");
        c.that(SceneSemantics.pagingSnapAxis(210f, 300f, 900f) == 300f, "pagingSnapAxis rounds up to next page");
        c.that(SceneSemantics.pagingSnapAxis(90f, 300f, 900f) == 0f, "pagingSnapAxis rounds down to page 0");
        c.that(SceneSemantics.pagingSnapAxis(310f, 200f, 500f) == 300f, "pagingSnapAxis clamps to max scroll");
        c.that(SceneSemantics.pagingSnapAxis(Float.NaN, 200f, 500f) == 0f, "pagingSnapAxis handles NaN");
        c.that(SceneSemantics.pagingSnapAxis(50f, 1e-5f, 1000f) == 50f, "pagingSnapAxis guards sub-epsilon viewport");
        final float huge = SceneSemantics.pagingSnapAxis(1e7f, 1e-3f, 2e7f);
        c.that(Float.isFinite(huge) && huge >= 0f && huge <= 2e7f, "pagingSnapAxis avoids int overflow on tiny viewport");
        c.that(Math.abs(huge - 1e7f) <= 1.0f, "pagingSnapAxis preserves large offset without int wrap");
        final float[] rect = new float[4];
        c.that(SceneSemantics.scrollPrepareRect(0f, 200f, 300f, 200f, 300f, 2000f, 0f, 2000f, rect), "prepareRect downward");
        c.that(rect[0] == 0f && rect[1] == 200f && rect[2] == 300f && rect[3] == 600f, "prepareRect caps at +2 viewports");
        c.that(SceneSemantics.scrollPrepareRect(0f, 500f, 300f, 200f, 300f, 2000f, 0f, -2000f, rect), "prepareRect upward");
        c.that(rect[0] == 0f && rect[1] == 100f && rect[2] == 300f && rect[3] == 600f, "prepareRect extends upward");
        c.that(SceneSemantics.scrollPrepareRect(0f, 1750f, 300f, 200f, 300f, 2000f, 0f, 3000f, rect), "prepareRect clamped");
        c.that(rect[1] == 1750f && rect[3] == 250f, "prepareRect clamps to content extent");
        c.that(!SceneSemantics.scrollPrepareRect(0f, 0f, 0f, 200f, 300f, 2000f, 0f, 1000f, rect), "prepareRect rejects 0 viewport");
        c.that(!SceneSemantics.scrollPrepareRect(0f, 0f, 300f, 200f, 300f, 2000f, 0f, -2000f, rect), "prepareRect skips top boundary");
        c.that(!SceneSemantics.scrollPrepareRect(0f, 1800f, 300f, 200f, 300f, 2000f, 0f, 2000f, rect), "prepareRect skips bottom boundary");
        c.that(!SceneSemantics.scrollPrepareRect(0f, 0f, 300f, 200f, 2000f, 200f, -2000f, 0f, rect), "prepareRect skips left boundary");
        c.that(!SceneSemantics.scrollPrepareRect(1700f, 0f, 300f, 200f, 2000f, 200f, 2000f, 0f, rect), "prepareRect skips right boundary");
        c.that(!SceneSemantics.scrollPrepareRect(0f, 0f, 300f, 200f, 300f, 200f, 2000f, 2000f, rect), "prepareRect skips non-scrollable container");
        c.that(!SceneSemantics.scrollPrepareRect(0f, 500f, 300f, 200f, 300f, 2000f, 0f, 0f, rect), "prepareRect skips zero velocity");
    }

    static void androidKeys(Check c) {
        c.that(AndroidKeys.key(29, 'a').equals("a") && AndroidKeys.code(29).equals("KeyA"), "letter");
        c.that(AndroidKeys.key(29, 'A').equals("A"), "shifted letter keeps the produced character");
        c.that(AndroidKeys.key(7, '0').equals("0") && AndroidKeys.code(16).equals("Digit9"), "digits");
        c.that(AndroidKeys.key(66, 0).equals("Enter") && AndroidKeys.key(66, '\n').equals("Enter"), "enter (control char ignored)");
        c.that(AndroidKeys.key(67, 0).equals("Backspace") && AndroidKeys.code(67).equals("Backspace"), "backspace");
        c.that(AndroidKeys.key(62, ' ').equals(" ") && AndroidKeys.code(62).equals("Space"), "space");
        c.that(AndroidKeys.key(21, 0).equals("ArrowLeft") && AndroidKeys.code(22).equals("ArrowRight"), "arrows");
        c.that(AndroidKeys.key(59, 0).equals("Shift") && AndroidKeys.code(60).equals("ShiftRight"), "modifiers");
        c.that(AndroidKeys.key(131, 0).equals("F1") && AndroidKeys.code(142).equals("F12"), "function keys");
        c.that(AndroidKeys.key(9999, 0).equals("Unidentified") && AndroidKeys.code(9999).isEmpty(), "unknown key");
        c.that(AndroidKeys.key(29, 0x1F600).equals("\ud83d\ude00"), "astral character");
        c.that(AndroidKeys.key(9999, 0x80000041).equals("Unidentified"), "dead-key combining flag is not a character");
        c.that(AndroidKeys.key(9999, 0x110000).equals("Unidentified"), "invalid code point");
    }

    static void pasteAndVisibilityWireParity(Check c) {
        final EventRingWriter w = new EventRingWriter(ByteBuffer.allocate(1024), 1);
        final EventRingWriter.PasteFile[] files = new EventRingWriter.PasteFile[] {
            new EventRingWriter.PasteFile("a.png", "image/png", new byte[] {(byte) 0x89, 0x50, 0x4E, 0x47})
        };
        w.paste(node(5), 77L, "hi", "<b>x</b>", files, false, NvAbi.EVENT_FLAG_MOD_CTRL | NvAbi.EVENT_FLAG_UTF8_BYTES);
        w.paste(node(5), 78L, "", null, null, true, 0);
        w.visibility(node(6), 79L, true, 0.5f, 100f, 50f, true);
        final ByteBuffer buf = w.buffer();
        final EventRingReader r = new EventRingReader().attach(buf, w.length());
        c.eq(r.count(), 3, "paste+visibility count");
        c.eq(r.event(0), NvAbi.INTERACTION_EVENT_PASTE, "paste event id");
        c.eq(r.flags(0), NvAbi.EVENT_FLAG_MOD_CTRL, "paste strips internal framing flags");
        c.eq(r.payloadU32(0, 0), NvAbi.PASTE_FLAG_HAS_TEXT | NvAbi.PASTE_FLAG_HAS_HTML | NvAbi.PASTE_FLAG_HAS_FILES, "paste flags");
        c.eq(r.payloadU32(0, 1), 1, "paste file count");
        c.eq(r.payloadU32(0, 2), 2, "paste text len");
        c.eq(r.payloadU32(0, 3), 8, "paste html len");
        final byte[] actual = r.bytes(0);
        final byte[] expected = new byte[] {
            0x54, 0x53, 0x41, 0x50, 2, 0, 0, 0, 8, 0, 0, 0, 1, 0, 0, 0,
            'h', 'i', '<', 'b', '>', 'x', '<', '/', 'b', '>',
            5, 0, 0, 0, 9, 0, 0, 0, 4, 0, 0, 0,
            'a', '.', 'p', 'n', 'g', 'i', 'm', 'a', 'g', 'e', '/', 'p', 'n', 'g',
            (byte) 0x89, 0x50, 0x4E, 0x47
        };
        c.eq(actual.length, expected.length, "paste wire length");
        for (int i = 0; i < expected.length; i++) c.eq(actual[i], expected[i], "paste byte " + i);
        c.eq(r.payloadU32(1, 0), NvAbi.PASTE_FLAG_HAS_TEXT | NvAbi.PASTE_FLAG_TRUNCATED, "empty text + truncated flags");
        c.eq(r.bytes(1).length, 0, "empty text paste has 0 arena bytes");
        c.eq(r.event(2), NvAbi.LAYOUT_EVENT_VISIBILITY, "visibility event id");
        c.eq(r.payloadU32(2, 0), NvAbi.VISIBILITY_FLAG_VISIBLE | NvAbi.VISIBILITY_FLAG_INITIAL, "visibility flags");
        c.that(r.payloadF32(2, 1) == 0.5f && r.payloadF32(2, 2) == 100f && r.payloadF32(2, 3) == 50f, "visibility payload");
    }

}
