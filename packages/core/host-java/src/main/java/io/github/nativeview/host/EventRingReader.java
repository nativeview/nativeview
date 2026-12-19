package io.github.nativeview.host;

import io.github.nativeview.host.generated.NvAbi;
import java.nio.Buffer;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.nio.charset.StandardCharsets;

/**
 * Single-pass ingress-validated zero-copy reader over an {@code NV0V} v2 event batch
 * ({@code packages/core/abi/src/event/{wire,validated}.rs}).
 *
 * <p>{@link #attach} validates the 14-byte header, exact total length, every 64-byte
 * {@code NvEvent}'s arena span, framing flag exclusivity, inline key bounds, split-key /
 * custom-name boundaries, and UTF-8 validity once in place with zero allocations. Later indexed
 * reads are O(1) absolute buffer accesses.
 */
public final class EventRingReader {
    private static final ByteBuffer EMPTY_VIEW = ByteBuffer.allocate(0).asReadOnlyBuffer().order(ByteOrder.LITTLE_ENDIAN);

    private ByteBuffer buf;
    private ByteBuffer arenaBuf;
    private int eventsBase;
    private int count;
    private int arenaBase;
    private int arenaLen;
    private byte[] utf8Scratch;

    /** Validates and binds this reader to {@code buf[offset .. offset + length)}; throws {@link BinCodecException} on any error (leaving the reader detached). */
    public EventRingReader attach(ByteBuffer source, int offset, int length) {
        detach();
        if (source == null || offset < 0 || length < 0 || length > ((Buffer) source).limit() - offset) {
            throw new BinCodecException(BinCodecException.Kind.TRUNCATED, "invalid NV0V slice");
        }
        final ByteBuffer le = source.order() == ByteOrder.LITTLE_ENDIAN ? source : source.duplicate().order(ByteOrder.LITTLE_ENDIAN);
        if (length < EventRingWriter.HEADER_SIZE) {
            throw new BinCodecException(BinCodecException.Kind.TRUNCATED, "NV0V header");
        }
        final int magic = le.getInt(offset);
        if (magic != EventRingWriter.WIRE_MAGIC) {
            throw new BinCodecException(BinCodecException.Kind.INVALID_TAG, "bad NV0V magic 0x" + Integer.toHexString(magic));
        }
        final int version = le.getShort(offset + 4) & 0xFFFF;
        if (version != EventRingWriter.WIRE_VERSION) {
            throw new BinCodecException(BinCodecException.Kind.INVALID_TAG, "unsupported NV0V version " + version);
        }
        final long cnt = Integer.toUnsignedLong(le.getInt(offset + 6));
        final long blen = Integer.toUnsignedLong(le.getInt(offset + 10));
        final long evBytes = cnt * EventRingWriter.EVENT_SIZE;
        final long expected = EventRingWriter.HEADER_SIZE + evBytes + blen;
        if (cnt > Integer.MAX_VALUE / EventRingWriter.EVENT_SIZE || expected > length) {
            throw new BinCodecException(BinCodecException.Kind.TRUNCATED, "NV0V frame shorter than declared");
        }
        if (expected < length) {
            throw new BinCodecException(BinCodecException.Kind.TRAILING_BYTES, (length - expected) + " trailing bytes");
        }
        final int evBase = offset + EventRingWriter.HEADER_SIZE;
        final int aBase = evBase + (int) evBytes;
        final int aLen = (int) blen;
        final int n = (int) cnt;
        for (int i = 0; i < n; i++) {
            validateEvent(le, evBase + i * EventRingWriter.EVENT_SIZE, le, aBase, aLen, i);
        }
        this.buf = le;
        this.arenaBuf = le;
        this.eventsBase = evBase;
        this.count = n;
        this.arenaBase = aBase;
        this.arenaLen = aLen;
        return this;
    }

    /**
     * Validates and binds this reader directly to split {@code eventsBuf} ({@code eventCount}
     * contiguous 64-byte {@code NvEvent}s at {@code eventsOffset}) and {@code arenaBuf}
     * ({@code arenaLen} bytes at {@code arenaOffset}) with zero copies or wire framing.
     */
    public EventRingReader attachSlabs(
            ByteBuffer eventsBuf, int eventsOffset, int eventCount,
            ByteBuffer arenaBuf, int arenaOffset, int arenaLen) {
        detach();
        if (eventCount < 0 || arenaLen < 0 || eventsOffset < 0 || arenaOffset < 0
                || eventCount > Integer.MAX_VALUE / EventRingWriter.EVENT_SIZE) {
            throw new BinCodecException(BinCodecException.Kind.TRUNCATED, "invalid slab counts");
        }
        final int evBytes = eventCount * EventRingWriter.EVENT_SIZE;
        if (eventCount > 0 && (eventsBuf == null || evBytes > ((Buffer) eventsBuf).limit() - eventsOffset)) {
            throw new BinCodecException(BinCodecException.Kind.TRUNCATED, "events slab shorter than declared");
        }
        if (arenaLen > 0 && (arenaBuf == null || arenaLen > ((Buffer) arenaBuf).limit() - arenaOffset)) {
            throw new BinCodecException(BinCodecException.Kind.TRUNCATED, "arena slab shorter than declared");
        }
        final ByteBuffer evLe = eventsBuf == null ? EMPTY_VIEW
                : (eventsBuf.order() == ByteOrder.LITTLE_ENDIAN ? eventsBuf : eventsBuf.duplicate().order(ByteOrder.LITTLE_ENDIAN));
        final ByteBuffer arLe = arenaBuf == null ? EMPTY_VIEW
                : (arenaBuf.order() == ByteOrder.LITTLE_ENDIAN ? arenaBuf : arenaBuf.duplicate().order(ByteOrder.LITTLE_ENDIAN));
        for (int i = 0; i < eventCount; i++) {
            validateEvent(evLe, eventsOffset + i * EventRingWriter.EVENT_SIZE, arLe, arenaOffset, arenaLen, i);
        }
        this.buf = evLe;
        this.arenaBuf = arLe;
        this.eventsBase = eventsOffset;
        this.count = eventCount;
        this.arenaBase = arenaOffset;
        this.arenaLen = arenaLen;
        return this;
    }

    /** Validates and binds directly to split {@code eventsBuf[0..eventCount*64)} and {@code arenaBuf[0..arenaLen)}. */
    public EventRingReader attachSlabs(ByteBuffer eventsBuf, int eventCount, ByteBuffer arenaBuf, int arenaLen) {
        return attachSlabs(eventsBuf, 0, eventCount, arenaBuf, 0, arenaLen);
    }

    /** Validates and binds to {@code source[0 .. length)}. */
    public EventRingReader attach(ByteBuffer source, int length) {
        return attach(source, 0, length);
    }

    /** Validates and binds to {@code bytes}. */
    public EventRingReader attach(byte[] bytes) {
        return attach(ByteBuffer.wrap(bytes).order(ByteOrder.LITTLE_ENDIAN), 0, bytes.length);
    }

    /** Clears the attached buffer and counts. */
    public void detach() {
        buf = null;
        arenaBuf = null;
        eventsBase = count = arenaBase = arenaLen = 0;
    }

    private static void validateEvent(ByteBuffer le, int evAt, ByteBuffer arena, int arenaBase, int arenaLen, int index) {
        final long off = Integer.toUnsignedLong(le.getInt(evAt + NvAbi.EVENT_OFFSET_BYTES + NvAbi.RAW_EVENT_BYTES_OFFSET_OFFSET));
        final long len = Integer.toUnsignedLong(le.getInt(evAt + NvAbi.EVENT_OFFSET_BYTES + NvAbi.RAW_EVENT_BYTES_OFFSET_LEN));
        if (off > arenaLen || len > arenaLen - off) {
            throw new BinCodecException(BinCodecException.Kind.TRUNCATED, "event " + index + " arena span out of bounds");
        }
        final int sliceStart = arenaBase + (int) off;
        final int sliceLen = (int) len;
        final int flags = le.getInt(evAt + NvAbi.EVENT_OFFSET_FLAGS);
        final boolean hasUtf8 = (flags & NvAbi.EVENT_FLAG_UTF8_BYTES) != 0;
        final boolean hasInlineKey = (flags & NvAbi.EVENT_FLAG_INLINE_KEY_UTF8) != 0;
        final boolean hasSplitKey = (flags & NvAbi.EVENT_FLAG_KEY_SPLIT_BYTES) != 0;
        final boolean hasCustom = (flags & NvAbi.EVENT_FLAG_CUSTOM_NAMED) != 0;
        if ((hasInlineKey && hasSplitKey) || (hasCustom && (hasInlineKey || hasSplitKey))) {
            throw new BinCodecException(BinCodecException.Kind.INVALID_TAG, "event " + index + " conflicting framing flags");
        }
        if (hasUtf8 && !Utf8.isValid(arena, sliceStart, sliceLen)) {
            throw new BinCodecException(BinCodecException.Kind.INVALID_UTF8, "event " + index + " utf8 bytes");
        }
        if (hasInlineKey) {
            final long klen = Integer.toUnsignedLong(le.getInt(evAt + NvAbi.EVENT_OFFSET_PAYLOAD + 4));
            if (klen > NvAbi.EVENT_INLINE_KEY_CAP) {
                throw new BinCodecException(BinCodecException.Kind.TOO_LARGE, "event " + index + " inline key len " + klen);
            }
            if (!Utf8.isValid(le, evAt + NvAbi.EVENT_OFFSET_PAYLOAD + 8, (int) klen)) {
                throw new BinCodecException(BinCodecException.Kind.INVALID_UTF8, "event " + index + " inline key");
            }
        }
        if (hasSplitKey) {
            final long klen = Integer.toUnsignedLong(le.getInt(evAt + NvAbi.EVENT_OFFSET_PAYLOAD + 4));
            if (klen > sliceLen) {
                throw new BinCodecException(BinCodecException.Kind.TRUNCATED, "event " + index + " split key len " + klen);
            }
            final int kl = (int) klen;
            if (hasUtf8) {
                if (kl < sliceLen && (arena.get(sliceStart + kl) & 0xC0) == 0x80) {
                    throw new BinCodecException(BinCodecException.Kind.INVALID_UTF8, "event " + index + " split key boundary");
                }
            } else if (!Utf8.isValid(arena, sliceStart, kl) || !Utf8.isValid(arena, sliceStart + kl, sliceLen - kl)) {
                throw new BinCodecException(BinCodecException.Kind.INVALID_UTF8, "event " + index + " split key utf8");
            }
        }
        if (hasCustom) {
            final long nlen = Integer.toUnsignedLong(le.getInt(evAt + NvAbi.EVENT_OFFSET_PAYLOAD));
            if (nlen > sliceLen) {
                throw new BinCodecException(BinCodecException.Kind.TRUNCATED, "event " + index + " custom name len " + nlen);
            }
            if (!Utf8.isValid(arena, sliceStart, (int) nlen)) {
                throw new BinCodecException(BinCodecException.Kind.INVALID_UTF8, "event " + index + " custom name utf8");
            }
        }
    }

    public int count() {
        return count;
    }

    public int arenaLength() {
        return arenaLen;
    }

    public long timestamp(int i) {
        return buf.getLong(eventAt(i) + NvAbi.EVENT_OFFSET_TIMESTAMP);
    }

    public long tableBits(int i) {
        return buf.getLong(eventAt(i) + NvAbi.EVENT_OFFSET_TABLE);
    }

    public Key64 table(int i) {
        return Key64.of(tableBits(i));
    }

    private static final int NON_TEXT_FRAMING_MASK = NvAbi.EVENT_FLAG_INLINE_KEY_UTF8
            | NvAbi.EVENT_FLAG_KEY_SPLIT_BYTES
            | NvAbi.EVENT_FLAG_CUSTOM_NAMED;

    private static int canonicalHandle(int raw) {
        return (raw & SceneReader.INDEX_MASK) == 0 ? 0 : raw;
    }

    public int surface(int i) {
        return canonicalHandle(buf.getInt(eventAt(i) + NvAbi.EVENT_OFFSET_SURFACE));
    }

    public int node(int i) {
        return canonicalHandle(buf.getInt(eventAt(i) + NvAbi.EVENT_OFFSET_NODE));
    }

    public int event(int i) {
        return buf.getInt(eventAt(i) + NvAbi.EVENT_OFFSET_EVENT);
    }

    public int flags(int i) {
        return buf.getInt(eventAt(i) + NvAbi.EVENT_OFFSET_FLAGS);
    }

    public boolean bubbles(int i) {
        return (flags(i) & NvAbi.EVENT_FLAG_NO_BUBBLE) == 0;
    }

    public int payloadU32(int i, int slot) {
        if (slot < 0 || slot >= 6) throw new IndexOutOfBoundsException("payload slot " + slot);
        return buf.getInt(eventAt(i) + NvAbi.EVENT_OFFSET_PAYLOAD + slot * 4);
    }

    public float payloadF32(int i, int slot) {
        return Float.intBitsToFloat(payloadU32(i, slot));
    }

    /** Pressed pointer buttons bitmask packed into {@code payload[3]} low 16 bits. */
    public int pointerButtons(int i) {
        return payloadU32(i, 3) & 0xFFFF;
    }

    /** Pointer device kind ({@code 0=mouse, 1=pen, 2=touch}) packed into {@code payload[3]} bits 16..23. */
    public int pointerType(int i) {
        return (payloadU32(i, 3) >>> NvAbi.POINTER_TYPE_SHIFT) & 0xFF;
    }

    /** W3C {@code isPrimary} ({@code payload[3]} bit 24). */
    public boolean isPrimary(int i) {
        return (payloadU32(i, 3) & NvAbi.POINTER_PRIMARY_BIT) != 0;
    }

    /** An untargeted host pointer sample the core resolves ({@code RAW_POINTER}). */
    public boolean isRawPointer(int i) {
        return (flags(i) & NvAbi.EVENT_FLAG_RAW_POINTER) != 0;
    }

    public int bytesOffset(int i) {
        return buf.getInt(eventAt(i) + NvAbi.EVENT_OFFSET_BYTES + NvAbi.RAW_EVENT_BYTES_OFFSET_OFFSET);
    }

    public int bytesLen(int i) {
        return buf.getInt(eventAt(i) + NvAbi.EVENT_OFFSET_BYTES + NvAbi.RAW_EVENT_BYTES_OFFSET_LEN);
    }

    /** Underlying arena buffer holding variable-length payloads for attached events. */
    public ByteBuffer arenaBuffer() {
        return arenaBuf;
    }

    /** Absolute byte offset inside {@link #arenaBuffer()} of event {@code i}'s raw bytes slice. */
    public int bytesSliceOffset(int i) {
        return arenaBase + bytesOffset(i);
    }

    /** Zero-copy read-only little-endian view over event {@code i}'s raw bytes slice. */
    public ByteBuffer bytesView(int i) {
        return sliceView(arenaBase + bytesOffset(i), bytesLen(i));
    }

    public byte[] bytes(int i) {
        return copySlice(arenaBuf, arenaBase + bytesOffset(i), bytesLen(i));
    }

    public String text(int i) {
        final int f = flags(i);
        if ((f & NvAbi.EVENT_FLAG_UTF8_BYTES) != 0 && (f & NON_TEXT_FRAMING_MASK) == 0) {
            return utf8(arenaBuf, arenaBase + bytesOffset(i), bytesLen(i));
        }
        return "";
    }

    public String key(int i) {
        final int at = eventAt(i);
        final int f = buf.getInt(at + NvAbi.EVENT_OFFSET_FLAGS);
        if ((f & NvAbi.EVENT_FLAG_INLINE_KEY_UTF8) != 0) {
            return utf8(buf, at + NvAbi.EVENT_OFFSET_PAYLOAD + 8, buf.getInt(at + NvAbi.EVENT_OFFSET_PAYLOAD + 4));
        }
        if ((f & NvAbi.EVENT_FLAG_KEY_SPLIT_BYTES) != 0) {
            return utf8(arenaBuf, arenaBase + bytesOffset(i), buf.getInt(at + NvAbi.EVENT_OFFSET_PAYLOAD + 4));
        }
        return "";
    }

    public String code(int i) {
        final int at = eventAt(i);
        final int f = buf.getInt(at + NvAbi.EVENT_OFFSET_FLAGS);
        if ((f & NvAbi.EVENT_FLAG_INLINE_KEY_UTF8) != 0 && (f & NvAbi.EVENT_FLAG_UTF8_BYTES) != 0) {
            return utf8(arenaBuf, arenaBase + bytesOffset(i), bytesLen(i));
        }
        if ((f & NvAbi.EVENT_FLAG_KEY_SPLIT_BYTES) != 0) {
            final int klen = buf.getInt(at + NvAbi.EVENT_OFFSET_PAYLOAD + 4);
            return utf8(arenaBuf, arenaBase + bytesOffset(i) + klen, bytesLen(i) - klen);
        }
        return "";
    }

    public String customName(int i) {
        final int at = eventAt(i);
        if ((buf.getInt(at + NvAbi.EVENT_OFFSET_FLAGS) & NvAbi.EVENT_FLAG_CUSTOM_NAMED) == 0) return "";
        return utf8(arenaBuf, arenaBase + bytesOffset(i), buf.getInt(at + NvAbi.EVENT_OFFSET_PAYLOAD));
    }

    /** Absolute byte offset inside {@link #arenaBuffer()} of event {@code i}'s custom data payload. */
    public int customDataOffset(int i) {
        final int at = eventAt(i);
        final int off = bytesOffset(i);
        if ((buf.getInt(at + NvAbi.EVENT_OFFSET_FLAGS) & NvAbi.EVENT_FLAG_CUSTOM_NAMED) == 0) {
            return arenaBase + off;
        }
        return arenaBase + off + buf.getInt(at + NvAbi.EVENT_OFFSET_PAYLOAD);
    }

    /** Byte length of event {@code i}'s custom data payload. */
    public int customDataLen(int i) {
        final int at = eventAt(i);
        final int len = bytesLen(i);
        if ((buf.getInt(at + NvAbi.EVENT_OFFSET_FLAGS) & NvAbi.EVENT_FLAG_CUSTOM_NAMED) == 0) {
            return len;
        }
        return len - buf.getInt(at + NvAbi.EVENT_OFFSET_PAYLOAD);
    }

    /** Zero-copy read-only little-endian view over event {@code i}'s custom data payload. */
    public ByteBuffer customDataView(int i) {
        final int at = eventAt(i);
        final int off = bytesOffset(i);
        final int len = bytesLen(i);
        if ((buf.getInt(at + NvAbi.EVENT_OFFSET_FLAGS) & NvAbi.EVENT_FLAG_CUSTOM_NAMED) == 0) {
            return sliceView(arenaBase + off, len);
        }
        final int nlen = buf.getInt(at + NvAbi.EVENT_OFFSET_PAYLOAD);
        return sliceView(arenaBase + off + nlen, len - nlen);
    }

    public byte[] customData(int i) {
        final int at = eventAt(i);
        final int off = bytesOffset(i);
        final int len = bytesLen(i);
        if ((buf.getInt(at + NvAbi.EVENT_OFFSET_FLAGS) & NvAbi.EVENT_FLAG_CUSTOM_NAMED) == 0) {
            return copySlice(arenaBuf, arenaBase + off, len);
        }
        final int nlen = buf.getInt(at + NvAbi.EVENT_OFFSET_PAYLOAD);
        return copySlice(arenaBuf, arenaBase + off + nlen, len - nlen);
    }

    private int eventAt(int i) {
        if (buf == null || i < 0 || i >= count) throw new IndexOutOfBoundsException("event " + i + " of " + count);
        return eventsBase + i * EventRingWriter.EVENT_SIZE;
    }

    private ByteBuffer sliceView(int at, int len) {
        if (len == 0) return EMPTY_VIEW;
        final ByteBuffer view = arenaBuf.asReadOnlyBuffer().order(ByteOrder.LITTLE_ENDIAN);
        ((Buffer) view).limit(at + len);
        ((Buffer) view).position(at);
        return view.slice().order(ByteOrder.LITTLE_ENDIAN);
    }

    private static void readInto(ByteBuffer src, int at, byte[] dst, int len) {
        if (len <= 0) return;
        if (src.hasArray()) {
            System.arraycopy(src.array(), src.arrayOffset() + at, dst, 0, len);
            return;
        }
        final int prevPos = ((Buffer) src).position();
        ((Buffer) src).position(at);
        try {
            src.get(dst, 0, len);
        } finally {
            ((Buffer) src).position(prevPos);
        }
    }

    private static byte[] copySlice(ByteBuffer src, int at, int len) {
        final byte[] out = new byte[len];
        readInto(src, at, out, len);
        return out;
    }

    private String utf8(ByteBuffer src, int at, int len) {
        if (len == 0) return "";
        if (src.hasArray()) {
            return new String(src.array(), src.arrayOffset() + at, len, StandardCharsets.UTF_8);
        }
        if (utf8Scratch == null || utf8Scratch.length < len) {
            utf8Scratch = new byte[Math.max(len, utf8Scratch == null ? 64 : utf8Scratch.length * 2)];
        }
        readInto(src, at, utf8Scratch, len);
        return new String(utf8Scratch, 0, len, StandardCharsets.UTF_8);
    }
}
