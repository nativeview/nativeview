package io.github.nativeview.host;

import io.github.nativeview.host.generated.NvAbi;
import java.nio.Buffer;
import java.nio.BufferOverflowException;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;

/**
 * Allocation-free writer of uniform 64-byte {@code NvEvent} batches in the {@code NV0V} v2 wire
 * format ({@code nativeview_abi::EventBatchBuf::to_wire_bytes}, byte-checked against the Rust-generated
 * {@code EventRingVectors}) into a reusable buffer, dispatched with {@link NativeRuntime#dispatchEvents}.
 *
 * <p>Wire layout: 14-byte header ({@code "NV0V"}, {@code u16 version = 2}, {@code u32 count},
 * {@code u32 bytes_len}), followed by {@code count} contiguous 64-byte {@code NvEvent} records,
 * followed by the {@code bytes_len}-byte shared arena. Events are written directly into the target
 * buffer at {@code HEADER_SIZE + i * 64} while arena bytes accumulate in a reused scratch array
 * and are flushed at {@link #buffer()}. A write that does not fit throws
 * {@link BufferOverflowException}, a lone surrogate {@link BinCodecException}; both leave the
 * batch intact.
 */
public final class EventRingWriter {
    /** Little-endian {@code "NV0V"} wire magic. */
    public static final int WIRE_MAGIC = 0x5630564E;
    /** {@code NV0V} wire format version for 64-byte {@code NvEvent} records. */
    public static final int WIRE_VERSION = 2;
    /** Header size: {@code magic[4] + version:u16 + count:u32 + bytes_len:u32}. */
    public static final int HEADER_SIZE = 14;
    /** Stride of one uniform {@code NvEvent} record (64 bytes). */
    public static final int EVENT_SIZE = NvAbi.SIZEOF_EVENT;

    private static final int INTERNAL_FRAMING_MASK = NvAbi.EVENT_FLAG_UTF8_BYTES
            | NvAbi.EVENT_FLAG_INLINE_KEY_UTF8
            | NvAbi.EVENT_FLAG_CUSTOM_NAMED
            | NvAbi.EVENT_FLAG_KEY_SPLIT_BYTES;

    private static final long TABLE_INTERACTION = NvAbi.TABLE_INTERACTION.value();
    private static final long TABLE_SCROLL = NvAbi.TABLE_SCROLL.value();
    private static final long TABLE_LAYOUT = NvAbi.TABLE_LAYOUT.value();
    private static final long TABLE_CUSTOM = NvAbi.TABLE_CUSTOM.value();

    private final ByteBuffer buf;
    private final int eventsOffset;
    private final boolean directSlabs;
    private final int surfaceId;
    private int count;
    private ByteBuffer arenaBuf;
    private int arenaLen;
    private boolean dirty;

    /** Writes an {@code NV0V} v2 frame into {@code buf} (direct for zero-copy dispatch) from offset 0. */
    public EventRingWriter(ByteBuffer buf, int surfaceId) {
        this(buf, HEADER_SIZE, false, surfaceId);
    }

    /**
     * Creates a split-slab writer storing 64-byte {@code NvEvent} records directly in {@code buf}
     * starting at {@code eventsByteOffset} (64-byte aligned for zero-copy JNI dispatch) and arena
     * bytes in an off-heap direct {@link ByteBuffer} with zero heap staging or arena flush copy.
     */
    public static EventRingWriter forDirectSlabs(ByteBuffer buf, int eventsByteOffset, int surfaceId) {
        if (buf == null || !buf.isDirect() || eventsByteOffset < 0 || eventsByteOffset > buf.capacity()) {
            throw new IllegalArgumentException("direct slab buffer invalid: offset " + eventsByteOffset);
        }
        return new EventRingWriter(buf, eventsByteOffset, true, surfaceId);
    }

    private EventRingWriter(ByteBuffer buf, int eventsOffset, boolean directSlabs, int surfaceId) {
        if (buf == null || buf.capacity() < eventsOffset) {
            throw new IllegalArgumentException("buffer capacity must be >= " + eventsOffset);
        }
        this.buf = buf.order(ByteOrder.LITTLE_ENDIAN);
        this.eventsOffset = eventsOffset;
        this.directSlabs = directSlabs;
        this.surfaceId = surfaceId;
        this.arenaBuf = allocArena(256, buf.isDirect());
        reset();
    }

    private static ByteBuffer allocArena(int capacity, boolean direct) {
        return (direct ? ByteBuffer.allocateDirect(capacity) : ByteBuffer.allocate(capacity))
                .order(ByteOrder.LITTLE_ENDIAN);
    }

    /** {@code true} when backed by split direct slabs (zero-copy aligned dispatch). */
    public boolean isDirectSlabs() {
        return directSlabs;
    }

    /** Backing buffer holding {@link #count()} contiguous 64-byte {@code NvEvent}s at {@link #eventsByteOffset()}. */
    public ByteBuffer eventsBuffer() {
        return buf;
    }

    /** Byte offset of event 0 inside {@link #eventsBuffer()}. */
    public int eventsByteOffset() {
        return eventsOffset;
    }

    /** Backing buffer holding {@link #arenaLength()} arena bytes starting at offset 0. */
    public ByteBuffer arenaBuffer() {
        return arenaBuf;
    }

    /** Encodes pointer button index {@code 0..7} into {@code NvEvent::flags} bits {@code 8..10}. */
    public static int pointerButtonFlag(int button) {
        return (button & 0x7) << NvAbi.EVENT_FLAG_BUTTON_SHIFT;
    }

    /** Copies all pending events and arena bytes into {@code bigger}, returning a writer over it. */
    public EventRingWriter copyTo(ByteBuffer bigger) {
        return copyTo(bigger, directSlabs ? 0 : HEADER_SIZE, directSlabs);
    }

    /** Copies all pending events and arena bytes into {@code bigger} at {@code targetEventsOffset}. */
    public EventRingWriter copyTo(ByteBuffer bigger, int targetEventsOffset, boolean targetDirectSlabs) {
        final int eventBytes = count * EVENT_SIZE;
        final int needed = targetDirectSlabs
                ? targetEventsOffset + eventBytes
                : targetEventsOffset + eventBytes + arenaLen;
        if (bigger == null || bigger.capacity() < needed) {
            throw new IllegalArgumentException("target buffer capacity too small for " + needed + " bytes");
        }
        final EventRingWriter next = targetDirectSlabs
                ? forDirectSlabs(bigger, targetEventsOffset, surfaceId)
                : new EventRingWriter(bigger, surfaceId);
        if (count > 0) {
            final ByteBuffer src = buf.duplicate();
            ((Buffer) src).position(eventsOffset);
            ((Buffer) src).limit(eventsOffset + eventBytes);
            ((Buffer) next.buf).position(next.eventsOffset);
            next.buf.put(src);
        }
        if (arenaLen > 0) {
            next.ensureArena(arenaLen);
            copyArenaBytes(arenaBuf, next.arenaBuf, arenaLen);
        }
        next.count = count;
        next.arenaLen = arenaLen;
        next.dirty = true;
        return next;
    }

    private static void copyArenaBytes(ByteBuffer src, ByteBuffer dst, int len) {
        if (src.hasArray() && dst.hasArray()) {
            System.arraycopy(src.array(), src.arrayOffset(), dst.array(), dst.arrayOffset(), len);
            return;
        }
        final int sPos = ((Buffer) src).position(), sLim = ((Buffer) src).limit();
        final int dPos = ((Buffer) dst).position(), dLim = ((Buffer) dst).limit();
        ((Buffer) src).limit(len);
        ((Buffer) src).position(0);
        ((Buffer) dst).limit(len);
        ((Buffer) dst).position(0);
        dst.put(src);
        ((Buffer) src).limit(sLim);
        ((Buffer) src).position(sPos);
        ((Buffer) dst).limit(dLim);
        ((Buffer) dst).position(dPos);
    }

    /** Rolls back to an earlier {@code (count(), arenaLength())} snapshot (drops later events). */
    public EventRingWriter truncate(int count, int arenaLength) {
        if (count < 0 || count > this.count || arenaLength < 0 || arenaLength > this.arenaLen) {
            throw new IllegalArgumentException("truncate past batch: " + count + " / " + arenaLength);
        }
        this.count = count;
        this.arenaLen = arenaLength;
        this.dirty = true;
        return this;
    }

    /** Empties the batch (leaves a valid 14-byte empty {@code NV0V} v2 header in wire mode). */
    public EventRingWriter reset() {
        count = 0;
        arenaLen = 0;
        dirty = false;
        ((Buffer) buf).clear();  // `Buffer` receivers: Java 9 covariant overrides break old Android
        if (!directSlabs) writeHeader();
        ((Buffer) buf).position(eventsOffset);
        return this;
    }

    public int count() {
        return count;
    }

    public int arenaLength() {
        return arenaLen;
    }

    public int capacity() {
        return buf.capacity();
    }

    /** Encoded {@code NV0V} v2 frame byte length (the {@code length} to pass to {@link NativeRuntime#dispatchEvents}). */
    public int length() {
        return eventsOffset + count * EVENT_SIZE + arenaLen;
    }

    /**
     * Flushes the {@code NV0V} v2 header and trailing byte arena into the backing buffer and
     * returns it with {@code position() == length()}.
     */
    public ByteBuffer buffer() {
        if (dirty) {
            if (!directSlabs) writeHeader();
            final int arenaAt = eventsOffset + count * EVENT_SIZE;
            ((Buffer) buf).clear();
            ((Buffer) buf).position(arenaAt);
            if (arenaLen > 0) {
                if (arenaBuf.hasArray()) {
                    buf.put(arenaBuf.array(), arenaBuf.arrayOffset(), arenaLen);
                } else {
                    final int prevLim = ((Buffer) arenaBuf).limit();
                    ((Buffer) arenaBuf).limit(arenaLen);
                    ((Buffer) arenaBuf).position(0);
                    buf.put(arenaBuf);
                    ((Buffer) arenaBuf).limit(prevLim);
                    ((Buffer) arenaBuf).position(0);
                }
            }
            dirty = false;
        }
        return buf;
    }

    public EventRingWriter press(int nodeId, long timestampUs, float x, float y) {
        return writeEvent(TABLE_INTERACTION, NvAbi.INTERACTION_EVENT_PRESS, nodeId, timestampUs, 0,
                Float.floatToRawIntBits(x), Float.floatToRawIntBits(y), 0, 0, 0, 0, 0, 0);
    }

    /** A request for the context menu with a long press of a finger, or what a screen reader does in place of one. */
    public EventRingWriter contextMenu(int nodeId, long timestampUs, float x, float y) {
        return writeEvent(TABLE_INTERACTION, NvAbi.INTERACTION_EVENT_CONTEXT_MENU, nodeId, timestampUs, 0,
                Float.floatToRawIntBits(x), Float.floatToRawIntBits(y),
                NvAbi.MENU_INPUT_TOUCH, NvAbi.POINTER_TYPE_TOUCH << NvAbi.POINTER_TYPE_SHIFT, 0, 0, 0, 0);
    }

    public EventRingWriter focus(int nodeId, long timestampUs) {
        return writeEvent(TABLE_INTERACTION, NvAbi.INTERACTION_EVENT_FOCUS, nodeId, timestampUs, 0,
                0, 0, 0, 0, 0, 0, 0, 0);
    }

    public EventRingWriter blur(int nodeId, long timestampUs) {
        return writeEvent(TABLE_INTERACTION, NvAbi.INTERACTION_EVENT_BLUR, nodeId, timestampUs, 0,
                0, 0, 0, 0, 0, 0, 0, 0);
    }

    /** Keyboard event ({@code NvAbi.INTERACTION_EVENT_KEY_DOWN} / {@code _KEY_UP}). */
    public EventRingWriter key(int interactionEvent, int nodeId, long timestampUs, String key, String code, int flags, int keyCode) {
        final int keyLen = Utf8.encodedLength(key);
        final int codeLen = Utf8.encodedLength(code);
        final int baseFlags = flags & ~INTERNAL_FRAMING_MASK;
        if (keyLen <= NvAbi.EVENT_INLINE_KEY_CAP) {
            requireRoom(codeLen);
            final int off = codeLen == 0 ? 0 : appendUtf8(code, codeLen);
            final int f = baseFlags | NvAbi.EVENT_FLAG_INLINE_KEY_UTF8
                    | (codeLen > 0 ? NvAbi.EVENT_FLAG_UTF8_BYTES : 0);
            final int base = beginEvent(TABLE_INTERACTION, interactionEvent, nodeId, timestampUs, f, off, codeLen);
            buf.putInt(base + NvAbi.EVENT_OFFSET_PAYLOAD, keyCode);
            buf.putInt(base + NvAbi.EVENT_OFFSET_PAYLOAD + 4, keyLen);
            writeInlineKey(base + NvAbi.EVENT_OFFSET_PAYLOAD + 8, key, keyLen);
            return finishEvent();
        }
        final long pairLen = (long) keyLen + codeLen;
        requireRoom(pairLen);
        final int off = arenaLen;
        appendUtf8(key, keyLen);
        if (codeLen > 0) appendUtf8(code, codeLen);
        final int f = baseFlags | NvAbi.EVENT_FLAG_KEY_SPLIT_BYTES | NvAbi.EVENT_FLAG_UTF8_BYTES;
        return writeEvent(TABLE_INTERACTION, interactionEvent, nodeId, timestampUs, f,
                keyCode, keyLen, 0, 0, 0, 0, off, (int) pairLen);
    }

    public EventRingWriter keyDown(int nodeId, long timestampUs, String key, String code, int flags, int keyCode) {
        return key(NvAbi.INTERACTION_EVENT_KEY_DOWN, nodeId, timestampUs, key, code, flags, keyCode);
    }

    public EventRingWriter keyUp(int nodeId, long timestampUs, String key, String code, int flags, int keyCode) {
        return key(NvAbi.INTERACTION_EVENT_KEY_UP, nodeId, timestampUs, key, code, flags, keyCode);
    }

    /** One file or image entry carried inside a clipboard paste event. */
    public static final class PasteFile {
        public final String name, mime;
        public final byte[] bytes;
        public PasteFile(String name, String mime, byte[] bytes) {
            this.name = name == null ? "" : name; this.mime = mime == null ? "" : mime; this.bytes = bytes == null ? new byte[0] : bytes;
        }
    }

    /** Clipboard paste event carrying optional plain {@code text} and rich {@code html}. */
    public EventRingWriter paste(int nodeId, long timestampUs, String text, String html, int flags) {
        return paste(nodeId, timestampUs, text, html, null, false, flags);
    }

    /** Full clipboard paste event (text, HTML, files, truncation) written straight into the arena. */
    public EventRingWriter paste(int nodeId, long timestampUs, String text, String html, PasteFile[] files, boolean truncated, int flags) {
        final int tLen = text == null ? 0 : Utf8.encodedLength(text), hLen = html == null ? 0 : Utf8.encodedLength(html);
        final int cleanFlags = flags & ~(INTERNAL_FRAMING_MASK | POINTER_BUILDER_BITS);
        long total = (long) NvAbi.PASTE_HEADER_BYTES + tLen + hLen;
        if (total > NvAbi.PASTE_MAX_PAYLOAD_BYTES) throw new IllegalArgumentException("paste payload exceeds cap");
        int kept = 0; final int nFiles = files == null ? 0 : files.length;
        for (int i = 0; i < nFiles; i++) {
            if (kept >= NvAbi.PASTE_MAX_FILES) { truncated = true; break; }
            final PasteFile f = files[i]; if (f == null) continue;
            final long need = (long) NvAbi.PASTE_FILE_HEADER_BYTES + Utf8.encodedLength(f.name) + Utf8.encodedLength(f.mime) + f.bytes.length;
            if (need > NvAbi.PASTE_MAX_PAYLOAD_BYTES - total) { truncated = true; break; }
            total += need; kept++;
        }
        final int pf = (text != null ? NvAbi.PASTE_FLAG_HAS_TEXT : 0) | (html != null ? NvAbi.PASTE_FLAG_HAS_HTML : 0)
                | (kept > 0 ? NvAbi.PASTE_FLAG_HAS_FILES : 0) | (truncated ? NvAbi.PASTE_FLAG_TRUNCATED : 0);
        if (tLen == 0 && hLen == 0 && kept == 0) return writeEvent(TABLE_INTERACTION, NvAbi.INTERACTION_EVENT_PASTE, nodeId, timestampUs, cleanFlags, pf, 0, 0, 0, 0, 0, 0, 0);
        requireRoom(total); final int off = arenaLen; ensureArena(off + (int) total);
        arenaBuf.putInt(off, NvAbi.PASTE_WIRE_MAGIC); arenaBuf.putInt(off + 4, tLen); arenaBuf.putInt(off + 8, hLen); arenaBuf.putInt(off + 12, kept);
        arenaLen = off + NvAbi.PASTE_HEADER_BYTES;
        if (tLen > 0) appendUtf8(text, tLen); if (hLen > 0) appendUtf8(html, hLen);
        for (int i = 0, w = 0; i < nFiles && w < kept; i++) {
            final PasteFile f = files[i]; if (f == null) continue;
            final int nl = Utf8.encodedLength(f.name), ml = Utf8.encodedLength(f.mime), dl = f.bytes.length;
            arenaBuf.putInt(arenaLen, nl); arenaBuf.putInt(arenaLen + 4, ml); arenaBuf.putInt(arenaLen + 8, dl);
            arenaLen += NvAbi.PASTE_FILE_HEADER_BYTES;
            if (nl > 0) appendUtf8(f.name, nl); if (ml > 0) appendUtf8(f.mime, ml); if (dl > 0) appendBytes(f.bytes, dl);
            w++;
        }
        return writeEvent(TABLE_INTERACTION, NvAbi.INTERACTION_EVENT_PASTE, nodeId, timestampUs, cleanFlags, pf, kept, tLen, hLen, 0, 0, off, (int) total);
    }

    /** Pointer event ({@code NvAbi.INTERACTION_EVENT_POINTER_*}). */
    public EventRingWriter pointer(int interactionEvent, int nodeId, long timestampUs, float x, float y, int pointerId, int flags) {
        return pointer(interactionEvent, nodeId, timestampUs, x, y, pointerId, 0, 0, flags);
    }

    /** Pointer event with pressed-button bitmask ({@code payload[3]} low 16 bits) and pointer type ({@code 0=mouse, 1=pen, 2=touch}). */
    public EventRingWriter pointer(
            int interactionEvent, int nodeId, long timestampUs, float x, float y,
            int pointerId, int buttons, int pointerType, int flags) {
        return pointer(interactionEvent, nodeId, timestampUs, x, y, pointerId, buttons, pointerType, false, flags);
    }

    /** Targeted pointer event carrying W3C {@code isPrimary} ({@code payload[3]} bit 24). */
    public EventRingWriter pointer(
            int interactionEvent, int nodeId, long timestampUs, float x, float y,
            int pointerId, int buttons, int pointerType, boolean isPrimary, int flags) {
        return writeEvent(TABLE_INTERACTION, interactionEvent, nodeId, timestampUs,
                flags & ~(INTERNAL_FRAMING_MASK | POINTER_BUILDER_BITS),
                Float.floatToRawIntBits(x), Float.floatToRawIntBits(y), pointerId,
                pointerWord3(buttons, pointerType, isPrimary), 0, 0, 0, 0);
    }

    /**
     * Untargeted OS pointer sample ({@code RAW_POINTER}, Rust {@code push_pointer_raw} /
     * {@code try_push_pointer_raw_ext}) the core resolves against the laid-out scene: hit test, W3C
     * capture, {@code isPrimary}, {@code :hover} / {@code :active}. A non-null {@code ext} ({@code
     * [pressure, tangentialPressure, tiltX, tiltY, twist, width, height]}) adds the {@code NvPointerExt}
     * record, written straight into the arena (no per-sample allocation) with every value clamped
     * into the range ingress accepts (non-finite: 0), as the TS / Dart / Swift / C++ writers do.
     */
    public EventRingWriter pointerRaw(
            int interactionEvent, long timestampUs, float x, float y,
            int pointerId, int buttons, int pointerType, int flags, float[] ext) {
        final int base = (flags & ~(INTERNAL_FRAMING_MASK | POINTER_BUILDER_BITS)) | NvAbi.EVENT_FLAG_RAW_POINTER;
        final int p0 = Float.floatToRawIntBits(x);
        final int p1 = Float.floatToRawIntBits(y);
        final int p3 = pointerWord3(buttons, pointerType, false);
        if (ext == null) {
            return writeEvent(TABLE_INTERACTION, interactionEvent, 0, timestampUs, base, p0, p1, pointerId, p3, 0, 0, 0, 0);
        }
        if (ext.length != 7) throw new IllegalArgumentException("NvPointerExt takes 7 floats, got " + ext.length);
        final int len = NvAbi.POINTER_EXT_SIZE;
        requireRoom(len);
        final int off = arenaLen;
        ensureArena(off + len);
        for (int i = 0; i < 7; i++) {
            final float v = ext[i];
            final float fit = Float.isFinite(v) ? Math.min(EXT_MAX[i], Math.max(EXT_MIN[i], v)) : 0f;
            arenaBuf.putInt(off + 4 * i, Float.floatToRawIntBits(fit));
        }
        arenaBuf.putInt(off + 28, 0); // coalesced_count
        arenaLen = off + len;
        return writeEvent(TABLE_INTERACTION, interactionEvent, 0, timestampUs, base | NvAbi.EVENT_FLAG_POINTER_EXT,
                p0, p1, pointerId, p3, 0, 0, off, len);
    }

    /**
     * Press-drag-release scrub sample ({@code SCRUB}, Rust {@code push_pointer_scrub}) of the contact
     * that opened a menu: {@code POINTER_DOWN} starts where it rests, {@code POINTER_MOVE} highlights,
     * {@code POINTER_UP} activates, {@code POINTER_CANCEL} ends. The host-tested target is {@code
     * nodeId}, or the host-owned row {@code hostRow} (nonzero token) when {@code nodeId} is 0; both 0:
     * over nothing.
     */
    public EventRingWriter pointerScrub(
            int interactionEvent, long timestampUs, float x, float y, int pointerId, int pointerType,
            int nodeId, int hostRow) {
        return writeEvent(TABLE_INTERACTION, interactionEvent, nodeId, timestampUs, NvAbi.EVENT_FLAG_SCRUB,
                Float.floatToRawIntBits(x), Float.floatToRawIntBits(y), pointerId,
                pointerWord3(0, pointerType, true), nodeId == 0 ? hostRow : 0, 0, 0, 0);
    }

    /**
     * Untargeted OS trackpad sample ({@code RAW_POINTER}, Rust {@code try_push_trackpad_raw}) the core
     * hit-tests at its focal point: {@code delta} is the scale multiplier of a {@code Magnify}
     * ({@code > 0}, 1 = no change) or the clockwise radians of a {@code Rotate}; {@code phase} is a
     * {@code NvAbi.TRACKPAD_PHASE_*} value and only modifier flags are kept. A sample ingress would
     * reject is dropped (returns {@code false}).
     */
    public boolean trackpadRaw(int interactionEvent, long timestampUs, float x, float y, float delta, int phase, int flags) {
        final boolean magnify = interactionEvent == NvAbi.INTERACTION_EVENT_MAGNIFY;
        if ((!magnify && interactionEvent != NvAbi.INTERACTION_EVENT_ROTATE) || !Float.isFinite(x) || !Float.isFinite(y)
                || !Float.isFinite(delta) || (magnify && !(delta > 0f))
                || phase < NvAbi.TRACKPAD_PHASE_BEGAN || phase > NvAbi.TRACKPAD_PHASE_CANCELLED) {
            return false;
        }
        writeEvent(TABLE_INTERACTION, interactionEvent, 0, timestampUs, (flags & MODIFIER_FLAGS) | NvAbi.EVENT_FLAG_RAW_POINTER,
                Float.floatToRawIntBits(x), Float.floatToRawIntBits(y), Float.floatToRawIntBits(delta), phase, 0, 0, 0, 0);
        return true;
    }

    /** {@link #trackpadRaw} of a pinch sample ({@code scale}: multiplier, {@code > 0}). */
    public boolean magnifyRaw(long timestampUs, float x, float y, float scale, int phase, int flags) {
        return trackpadRaw(NvAbi.INTERACTION_EVENT_MAGNIFY, timestampUs, x, y, scale, phase, flags);
    }

    /** {@link #trackpadRaw} of a rotation sample ({@code radians}: clockwise). */
    public boolean rotateRaw(long timestampUs, float x, float y, float radians, int phase, int flags) {
        return trackpadRaw(NvAbi.INTERACTION_EVENT_ROTATE, timestampUs, x, y, radians, phase, flags);
    }

    /** Modifier flags a trackpad sample keeps (Rust {@code EventFlags::MOD_MASK}). */
    private static final int MODIFIER_FLAGS = NvAbi.EVENT_FLAG_MOD_META | NvAbi.EVENT_FLAG_MOD_CTRL
            | NvAbi.EVENT_FLAG_MOD_SHIFT | NvAbi.EVENT_FLAG_MOD_ALT | NvAbi.EVENT_FLAG_MOD_REPEAT;

    /** W3C ranges of the {@code NvPointerExt} floats (pressure, tangential, tilt x / y, twist, width, height). */
    private static final float[] EXT_MIN = {0f, -1f, -90f, -90f, 0f, 0f, 0f};
    private static final float[] EXT_MAX = {1f, 1f, 90f, 90f, 359f, Float.MAX_VALUE, Float.MAX_VALUE};

    /** {@code payload[3]}: {@code buttons | type << 16 | isPrimary << 24}. */
    static int pointerWord3(int buttons, int pointerType, boolean isPrimary) {
        return (buttons & 0xFFFF) | ((pointerType & 0xFF) << NvAbi.POINTER_TYPE_SHIFT)
                | (isPrimary ? NvAbi.POINTER_PRIMARY_BIT : 0);
    }

    /** Flags only the pointer builders set (norm, raw sample, extension record, scrub). */
    private static final int POINTER_BUILDER_BITS =
            NvAbi.EVENT_FLAG_TARGET_LOCAL_NORM | NvAbi.EVENT_FLAG_RAW_POINTER | NvAbi.EVENT_FLAG_POINTER_EXT
                    | NvAbi.EVENT_FLAG_SCRUB;

    public EventRingWriter wheel(int nodeId, long timestampUs, float deltaX, float deltaY, int flags) {
        return writeEvent(TABLE_INTERACTION, NvAbi.INTERACTION_EVENT_WHEEL, nodeId, timestampUs, flags & ~INTERNAL_FRAMING_MASK,
                Float.floatToRawIntBits(deltaX), Float.floatToRawIntBits(deltaY), 0, 0, 0, 0, 0, 0);
    }

    /** Scroll offset plus content size. */
    public EventRingWriter scroll(int nodeId, long timestampUs, float x, float y, float contentWidth, float contentHeight) {
        return writeEvent(TABLE_SCROLL, NvAbi.SCROLL_EVENT_SCROLL, nodeId, timestampUs, 0,
                Float.floatToRawIntBits(x), Float.floatToRawIntBits(y),
                Float.floatToRawIntBits(contentWidth), Float.floatToRawIntBits(contentHeight), 0, 0, 0, 0);
    }

    /** Scroll container settled onto a scroll-snap target. */
    public EventRingWriter scrollSnap(int nodeId, long timestampUs, float x, float y, float contentWidth, float contentHeight) {
        return scrollSnap(nodeId, timestampUs, x, y, contentWidth, contentHeight, 0);
    }

    /** Scroll container settled onto a scroll-snap target with optional 1-based snapped item index ({@code 0} = none). */
    public EventRingWriter scrollSnap(
            int nodeId, long timestampUs, float x, float y, float contentWidth, float contentHeight, int itemIndexPlusOne) {
        return writeEvent(TABLE_SCROLL, NvAbi.SCROLL_EVENT_SNAP, nodeId, timestampUs, 0,
                Float.floatToRawIntBits(x), Float.floatToRawIntBits(y),
                Float.floatToRawIntBits(contentWidth), Float.floatToRawIntBits(contentHeight), itemIndexPlusOne, 0, 0, 0);
    }

    /** Speculative content rect {@code (x, y, width, height)} to pre-mount around the viewport. */
    public EventRingWriter scrollPrepare(int nodeId, long timestampUs, float x, float y, float width, float height) {
        return writeEvent(TABLE_SCROLL, NvAbi.SCROLL_EVENT_PREPARE, nodeId, timestampUs, 0,
                Float.floatToRawIntBits(x), Float.floatToRawIntBits(y),
                Float.floatToRawIntBits(width), Float.floatToRawIntBits(height), 0, 0, 0, 0);
    }

    /** Layout change: the node's new frame. */
    public EventRingWriter layout(int nodeId, long timestampUs, float x, float y, float width, float height) {
        return writeEvent(TABLE_LAYOUT, NvAbi.LAYOUT_EVENT_LAYOUT, nodeId, timestampUs, 0,
                Float.floatToRawIntBits(x), Float.floatToRawIntBits(y),
                Float.floatToRawIntBits(width), Float.floatToRawIntBits(height), 0, 0, 0, 0);
    }

    /** Viewport visibility transition report ({@code LAYOUT_EVENT_VISIBILITY}). */
    public EventRingWriter visibility(
            int nodeId, long timestampUs, boolean visible, float ratio, float width, float height, boolean initial) {
        final int vf = (visible ? NvAbi.VISIBILITY_FLAG_VISIBLE : 0) | (initial ? NvAbi.VISIBILITY_FLAG_INITIAL : 0);
        final float r = Float.isFinite(ratio) ? Math.min(1f, Math.max(0f, ratio)) : 0f;
        final float w = Float.isFinite(width) && width > 0f ? width : 0f;
        final float h = Float.isFinite(height) && height > 0f ? height : 0f;
        return writeEvent(TABLE_LAYOUT, NvAbi.LAYOUT_EVENT_VISIBILITY, nodeId, timestampUs, 0,
                vf, Float.floatToRawIntBits(r), Float.floatToRawIntBits(w), Float.floatToRawIntBits(h),
                0, 0, 0, 0);
    }

    /** Named custom event with opaque {@code data} ({@code null} = none). */
    public EventRingWriter custom(int nodeId, long timestampUs, String name, byte[] data) {
        return custom(nodeId, timestampUs, name, data, 0);
    }

    /** Named custom event with opaque {@code data} ({@code null} = none) and caller {@code flags} (e.g. {@code NvAbi.EVENT_FLAG_NO_BUBBLE}). */
    public EventRingWriter custom(int nodeId, long timestampUs, String name, byte[] data, int flags) {
        final int nameLen = Utf8.encodedLength(name);
        final int dataLen = data == null ? 0 : data.length;
        final long total = (long) nameLen + dataLen;
        requireRoom(total);
        final int off = total == 0 ? 0 : arenaLen;
        if (nameLen > 0) appendUtf8(name, nameLen);
        if (dataLen > 0) appendBytes(data, dataLen);
        final int f = (flags & ~INTERNAL_FRAMING_MASK) | NvAbi.EVENT_FLAG_CUSTOM_NAMED;
        return writeEvent(TABLE_CUSTOM, 0, nodeId, timestampUs, f,
                nameLen, 0, 0, 0, 0, 0, off, (int) total);
    }

    /** Arbitrary table event with 6 inline payload words and optional raw {@code data} ({@code null} = none). */
    public EventRingWriter tableEvent(
            long tableKey, int eventId, int nodeId, long timestampUs, int flags,
            int p0, int p1, int p2, int p3, int p4, int p5, byte[] data) {
        final int dataLen = data == null ? 0 : data.length;
        requireRoom(dataLen);
        final int off = dataLen == 0 ? 0 : appendBytes(data, dataLen);
        return writeEvent(tableKey, eventId, nodeId, timestampUs, flags & ~INTERNAL_FRAMING_MASK,
                p0, p1, p2, p3, p4, p5, off, dataLen);
    }

    public EventRingWriter tableEvent(
            Key64 tableKey, int eventId, int nodeId, long timestampUs, int flags,
            int p0, int p1, int p2, int p3, int p4, int p5, byte[] data) {
        return tableEvent(tableKey.value(), eventId, nodeId, timestampUs, flags, p0, p1, p2, p3, p4, p5, data);
    }

    /** Arbitrary table event with 6 inline payload words and validated UTF-8 {@code text}. */
    public EventRingWriter tableEventText(
            long tableKey, int eventId, int nodeId, long timestampUs, int flags,
            int p0, int p1, int p2, int p3, int p4, int p5, String text) {
        final int len = Utf8.encodedLength(text);
        requireRoom(len);
        final int off = len == 0 ? 0 : appendUtf8(text, len);
        final int f = (flags & ~INTERNAL_FRAMING_MASK) | NvAbi.EVENT_FLAG_UTF8_BYTES;
        return writeEvent(tableKey, eventId, nodeId, timestampUs, f, p0, p1, p2, p3, p4, p5, off, len);
    }

    public EventRingWriter tableEventText(
            Key64 tableKey, int eventId, int nodeId, long timestampUs, int flags,
            int p0, int p1, int p2, int p3, int p4, int p5, String text) {
        return tableEventText(tableKey.value(), eventId, nodeId, timestampUs, flags, p0, p1, p2, p3, p4, p5, text);
    }

    private void requireRoom(long addedArena) {
        final long need = eventsOffset + (long) (count + 1) * EVENT_SIZE + arenaLen + addedArena;
        if (addedArena < 0 || need > buf.capacity()) throw new BufferOverflowException();
    }

    private EventRingWriter writeEvent(
            long tableKey, int eventId, int nodeId, long timestampUs, int flags,
            int p0, int p1, int p2, int p3, int p4, int p5, int bytesOff, int bytesLen) {
        requireRoom(0);
        final int base = beginEvent(tableKey, eventId, nodeId, timestampUs, flags, bytesOff, bytesLen);
        buf.putInt(base + NvAbi.EVENT_OFFSET_PAYLOAD, p0);
        buf.putInt(base + NvAbi.EVENT_OFFSET_PAYLOAD + 4, p1);
        buf.putInt(base + NvAbi.EVENT_OFFSET_PAYLOAD + 8, p2);
        buf.putInt(base + NvAbi.EVENT_OFFSET_PAYLOAD + 12, p3);
        buf.putInt(base + NvAbi.EVENT_OFFSET_PAYLOAD + 16, p4);
        buf.putInt(base + NvAbi.EVENT_OFFSET_PAYLOAD + 20, p5);
        return finishEvent();
    }

    private int beginEvent(long tableKey, int eventId, int nodeId, long timestampUs, int flags, int bytesOff, int bytesLen) {
        final int base = eventsOffset + count * EVENT_SIZE;
        buf.putLong(base + NvAbi.EVENT_OFFSET_TIMESTAMP, timestampUs);
        buf.putLong(base + NvAbi.EVENT_OFFSET_TABLE, tableKey);
        buf.putInt(base + NvAbi.EVENT_OFFSET_SURFACE, (surfaceId & SceneReader.INDEX_MASK) == 0 ? 0 : surfaceId);
        buf.putInt(base + NvAbi.EVENT_OFFSET_NODE, (nodeId & SceneReader.INDEX_MASK) == 0 ? 0 : nodeId);
        buf.putInt(base + NvAbi.EVENT_OFFSET_EVENT, eventId);
        buf.putInt(base + NvAbi.EVENT_OFFSET_FLAGS, flags);
        buf.putInt(base + NvAbi.EVENT_OFFSET_BYTES + NvAbi.RAW_EVENT_BYTES_OFFSET_OFFSET, bytesOff);
        buf.putInt(base + NvAbi.EVENT_OFFSET_BYTES + NvAbi.RAW_EVENT_BYTES_OFFSET_LEN, bytesLen);
        return base;
    }

    private EventRingWriter finishEvent() {
        count++;
        dirty = true;
        return this;
    }

    private void writeHeader() {
        buf.putInt(0, WIRE_MAGIC);
        buf.putShort(4, (short) WIRE_VERSION);
        buf.putInt(6, count);
        buf.putInt(10, arenaLen);
    }

    private void writeInlineKey(int at, String key, int keyLen) {
        // Zero-pad all 16 inline key bytes first, then encode UTF-8 directly into the first keyLen bytes.
        buf.putLong(at, 0L);
        buf.putLong(at + 8, 0L);
        if (keyLen == 0) return;
        Utf8.encode(key, buf, at);
    }

    private int appendUtf8(String s, int len) {
        final int off = arenaLen;
        ensureArena(off + len);
        Utf8.encode(s, arenaBuf, off);
        arenaLen = off + len;
        return off;
    }

    private int appendBytes(byte[] data, int len) {
        final int off = arenaLen;
        ensureArena(off + len);
        if (arenaBuf.hasArray()) {
            System.arraycopy(data, 0, arenaBuf.array(), arenaBuf.arrayOffset() + off, len);
        } else {
            final int prevPos = ((Buffer) arenaBuf).position();
            final int prevLim = ((Buffer) arenaBuf).limit();
            ((Buffer) arenaBuf).limit(off + len);
            ((Buffer) arenaBuf).position(off);
            arenaBuf.put(data, 0, len);
            ((Buffer) arenaBuf).limit(prevLim);
            ((Buffer) arenaBuf).position(prevPos);
        }
        arenaLen = off + len;
        return off;
    }

    private void ensureArena(int needed) {
        if (arenaBuf.capacity() >= needed) return;
        int cap = arenaBuf.capacity();
        while (cap < needed) cap = Math.max(needed, cap * 2);
        final ByteBuffer grown = allocArena(cap, arenaBuf.isDirect());
        if (arenaLen > 0) copyArenaBytes(arenaBuf, grown, arenaLen);
        arenaBuf = grown;
    }
}
