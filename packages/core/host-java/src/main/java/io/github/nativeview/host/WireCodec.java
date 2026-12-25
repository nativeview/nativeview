package io.github.nativeview.host;

import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.nio.charset.StandardCharsets;
import java.util.Arrays;

/**
 * Positional little-endian binary codec ({@link Writer} / {@link Reader}) bit-identical to Rust
 * {@code nativeview-codec} ({@code ByteWriter} / {@code ByteReader}), plus {@link ModStatus} and
 * {@link DirectException} for Kotlin/Java hosts. Phase 5 batch helpers live in {@link BatchRuntime}.
 */
public final class WireCodec {
    private WireCodec() {}

    /** Shared empty byte array (zero allocations for empty requests/replies). */
    public static final byte[] EMPTY_BYTES = new byte[0];
    private static final byte[] OPT_NONE = new byte[] { 0 };

    /** Hard DoS caps matching Rust {@code nativeview-codec} ({@code DEFAULT_MAX_BYTES/ITEMS/DEPTH}). */
    public static final int DEFAULT_MAX_BYTES = 16 * 1024 * 1024;
    public static final int DEFAULT_MAX_ITEMS = 65_536;
    public static final int DEFAULT_MAX_DEPTH = 64;

    /** Stores {@code v} little-endian at {@code buf[at..at + 4]}: the one u32 store of every Java codec. */
    public static void putU16(byte[] buf, int at, int v) {
        buf[at] = (byte) v;
        buf[at + 1] = (byte) (v >>> 8);
    }

    public static void putU32(byte[] buf, int at, int v) {
        buf[at] = (byte) v;
        buf[at + 1] = (byte) (v >>> 8);
        buf[at + 2] = (byte) (v >>> 16);
        buf[at + 3] = (byte) (v >>> 24);
    }

    /** Loads the little-endian {@code u32} bits at {@code buf[at..at + 4]}: the one u32 load of every Java codec. */
    public static int getU32(byte[] buf, int at) {
        return (buf[at] & 0xFF) | (buf[at + 1] & 0xFF) << 8 | (buf[at + 2] & 0xFF) << 16 | (buf[at + 3] & 0xFF) << 24;
    }

    /** Loads the little-endian {@code u64} bits at {@code buf[at..at + 8]}. */
    public static long getU64(byte[] buf, int at) {
        return (getU32(buf, at) & 0xFFFFFFFFL) | ((long) getU32(buf, at + 4) << 32);
    }

    /** Signed status codes of Direct-First Hybrid FFI (Rust {@code NvModStatus}, {@code #[repr(i32)]}). */
    public enum ModStatus {
        OK(0),
        OK_NONE(1),
        ERR_MESSAGE(-1),
        UNSUPPORTED(-2),
        PERMISSION_DENIED(-3),
        INVALID_ARG(-4),
        NOT_FOUND(-5),
        CANCELLED(-6),
        IO_ERROR(-7),
        INTERNAL_ERROR(-8),
        SCHEMA_MISMATCH(-9),
        NULL_HANDLE(-10),
        CODEC(-11);

        public final int code;

        ModStatus(int code) {
            this.code = code;
        }

        public static ModStatus fromCode(int code) {
            for (ModStatus s : values()) {
                if (s.code == code) return s;
            }
            return INTERNAL_ERROR;
        }

        /** Validates {@code code} as an exact {@code NvModStatus} discriminant, throwing CODEC on unknown values. */
        public static ModStatus decodeCode(int code) {
            for (ModStatus s : values()) {
                if (s.code == code) return s;
            }
            throw new DirectException(CODEC.code, "invalid ModStatus discriminant: " + code);
        }
    }

    public static int canonicalF32Bits(float v) {
        if (Float.isNaN(v)) return 0x7FC00000;
        if (v == 0.0f) return 0;
        return Float.floatToRawIntBits(v);
    }

    public static long canonicalF64Bits(double v) {
        if (Double.isNaN(v)) return 0x7FF8000000000000L;
        if (v == 0.0) return 0L;
        return Double.doubleToRawLongBits(v);
    }

    /** Strictly encodes {@code s} to UTF-8 bytes, rejecting lone UTF-16 surrogates. */
    public static byte[] utf8BytesStrict(CharSequence s) {
        final int len = Utf8.encodedLength(s);
        final byte[] out = new byte[len];
        Utf8.encode(s, out, 0);
        return out;
    }

    /** Zero-copy identity for raw {@code byte[]} arguments in generated overloads. */
    public static byte[] rawBytes(byte[] data) {
        return data;
    }

    /** Strict UTF-8 of {@code s} ({@link #utf8BytesStrict}) for generated {@code String} overloads. */
    public static byte[] rawBytes(CharSequence s) {
        return utf8BytesStrict(s);
    }

    /** A little-endian view of {@code bytes} ({@code null}: empty), as native transports hand out. */
    static ByteBuffer view(byte[] bytes) {
        return ByteBuffer.wrap(bytes == null ? EMPTY_BYTES : bytes).order(ByteOrder.LITTLE_ENDIAN);
    }

    /** Copies all remaining bytes of {@code buf} into a detached {@code byte[]} without mutating position. */
    public static byte[] copyRemaining(ByteBuffer buf) {
        if (buf == null) return EMPTY_BYTES;
        final int pos = buf.position();
        final int rem = buf.limit() - pos;
        if (rem <= 0) return EMPTY_BYTES;
        final byte[] out = new byte[rem];
        final ByteBuffer dup = buf.duplicate();
        dup.get(out);
        return out;
    }

    /** Strictly decodes raw UTF-8 bytes, rejecting invalid byte sequences. */
    public static String decodeRawStr(byte[] bytes) {
        if (bytes == null || bytes.length == 0) return "";
        if (!Utf8.isValid(bytes, 0, bytes.length)) {
            throw new DirectException(ModStatus.CODEC.code, "invalid UTF-8");
        }
        return new String(bytes, StandardCharsets.UTF_8);
    }

    /** Strictly decodes raw UTF-8 bytes from a {@link ByteBuffer} view without mutating its position. */
    public static String decodeRawStr(ByteBuffer buf) {
        if (buf == null) return "";
        final int pos = buf.position();
        final int len = buf.limit() - pos;
        if (len <= 0) return "";
        if (!Utf8.isValid(buf, pos, len)) {
            throw new DirectException(ModStatus.CODEC.code, "invalid UTF-8");
        }
        if (buf.hasArray()) {
            return new String(buf.array(), buf.arrayOffset() + pos, len, StandardCharsets.UTF_8);
        }
        final byte[] tmp = new byte[len];
        final ByteBuffer dup = buf.duplicate();
        dup.get(tmp);
        return new String(tmp, StandardCharsets.UTF_8);
    }

    /** Strictly decodes an {@code OptRawStr} payload ({@code [0]} or {@code [1, utf8...]}). */
    public static String decodeOptRawStr(byte[] bytes) {
        if (bytes == null || bytes.length == 0) {
            throw new DirectException(ModStatus.CODEC.code, "empty OptRawStr payload");
        }
        final int tag = bytes[0] & 0xFF;
        if (tag == 0) {
            if (bytes.length != 1) {
                throw new DirectException(ModStatus.CODEC.code, "trailing bytes after OptRawStr None");
            }
            return null;
        }
        if (tag != 1) {
            throw new DirectException(ModStatus.CODEC.code, "invalid OptRawStr tag: " + tag);
        }
        final int payloadLen = bytes.length - 1;
        if (payloadLen == 0) return "";
        if (!Utf8.isValid(bytes, 1, payloadLen)) {
            throw new DirectException(ModStatus.CODEC.code, "invalid UTF-8 in OptRawStr");
        }
        return new String(bytes, 1, payloadLen, StandardCharsets.UTF_8);
    }

    /** Strictly decodes an {@code OptRawStr} payload directly from a {@link ByteBuffer} view. */
    public static String decodeOptRawStr(ByteBuffer buf) {
        if (buf == null || !buf.hasRemaining()) {
            throw new DirectException(ModStatus.CODEC.code, "empty OptRawStr payload");
        }
        final int pos = buf.position();
        final int len = buf.limit() - pos;
        final int tag = buf.get(pos) & 0xFF;
        if (tag == 0) {
            if (len != 1) {
                throw new DirectException(ModStatus.CODEC.code, "trailing bytes after OptRawStr None");
            }
            return null;
        }
        if (tag != 1) {
            throw new DirectException(ModStatus.CODEC.code, "invalid OptRawStr tag: " + tag);
        }
        final int payloadLen = len - 1;
        if (payloadLen == 0) return "";
        if (!Utf8.isValid(buf, pos + 1, payloadLen)) {
            throw new DirectException(ModStatus.CODEC.code, "invalid UTF-8 in OptRawStr");
        }
        if (buf.hasArray()) {
            return new String(buf.array(), buf.arrayOffset() + pos + 1, payloadLen, StandardCharsets.UTF_8);
        }
        final byte[] tmp = new byte[payloadLen];
        final ByteBuffer dup = buf.duplicate();
        ((java.nio.Buffer) dup).position(pos + 1);
        dup.get(tmp);
        return new String(tmp, StandardCharsets.UTF_8);
    }

    /** Strictly decodes an {@code OptRawBytes} payload ({@code [0]} or {@code [1, bytes...]}). */
    public static byte[] decodeOptRawBytes(byte[] bytes) {
        if (bytes == null || bytes.length == 0) {
            throw new DirectException(ModStatus.CODEC.code, "empty OptRawBytes payload");
        }
        final int tag = bytes[0] & 0xFF;
        if (tag == 0) {
            if (bytes.length != 1) {
                throw new DirectException(ModStatus.CODEC.code, "trailing bytes after OptRawBytes None");
            }
            return null;
        }
        if (tag != 1) {
            throw new DirectException(ModStatus.CODEC.code, "invalid OptRawBytes tag: " + tag);
        }
        return Arrays.copyOfRange(bytes, 1, bytes.length);
    }

    /** Strictly decodes an {@code OptRawBytes} payload directly from a {@link ByteBuffer} view. */
    public static byte[] decodeOptRawBytes(ByteBuffer buf) {
        if (buf == null || !buf.hasRemaining()) {
            throw new DirectException(ModStatus.CODEC.code, "empty OptRawBytes payload");
        }
        final int pos = buf.position();
        final int len = buf.limit() - pos;
        final int tag = buf.get(pos) & 0xFF;
        if (tag == 0) {
            if (len != 1) {
                throw new DirectException(ModStatus.CODEC.code, "trailing bytes after OptRawBytes None");
            }
            return null;
        }
        if (tag != 1) {
            throw new DirectException(ModStatus.CODEC.code, "invalid OptRawBytes tag: " + tag);
        }
        final int payloadLen = len - 1;
        if (payloadLen == 0) return EMPTY_BYTES;
        final byte[] out = new byte[payloadLen];
        final ByteBuffer dup = buf.duplicate();
        ((java.nio.Buffer) dup).position(pos + 1);
        dup.get(out);
        return out;
    }

    /** Single-pass {@code OptRawStr} encoder ({@code [0]} or {@code [1, strict-utf8...]}). */
    public static byte[] encodeOptRawStr(String value) {
        if (value == null) return OPT_NONE;
        final int len = Utf8.encodedLength(value);
        final byte[] out = new byte[1 + len];
        out[0] = 1;
        Utf8.encode(value, out, 1);
        return out;
    }

    /** Encodes an {@code OptRawBytes} payload ({@code [0]} or {@code [1, bytes...]}). */
    public static byte[] encodeOptRawBytes(byte[] value) {
        if (value == null) return OPT_NONE;
        final byte[] out = new byte[1 + value.length];
        out[0] = 1;
        System.arraycopy(value, 0, out, 1, value.length);
        return out;
    }

    /** Encodes an {@code OptRawBytes} payload from strict UTF-8 text. */
    public static byte[] encodeOptRawBytes(String value) {
        return encodeOptRawStr(value);
    }

    public static final class Writer {
        /** Strings up to this many UTF-16 units get worst-case room instead of a measuring pass. */
        private static final int SINGLE_PASS_UNITS = 64 * 1024 / 3;

        private byte[] buf;
        private int len;

        public Writer() {
            this(64);
        }

        public Writer(int capacity) {
            buf = new byte[Math.max(capacity, 16)];
        }

        public void clear() {
            len = 0;
        }

        public int size() {
            return len;
        }

        public byte[] toByteArray() {
            return Arrays.copyOf(buf, len);
        }

        /** Backing array for zero-copy JNI {@code GetByteArrayRegion(arr, 0, size())}. */
        public byte[] backingArray() {
            return buf;
        }

        public ByteBuffer toDirectBuffer() {
            return HybridRuntime.directBuffer(buf, 0, len);
        }

        public void patchU32(int offset, int v) {
            if (offset < 0 || offset > len - 4) {
                throw new DirectException(ModStatus.CODEC.code, "patchU32 offset out of bounds");
            }
            WireCodec.putU32(buf, offset, v);
        }

        private void ensure(int extra) {
            if (extra < 0 || len > Integer.MAX_VALUE - extra) {
                throw new DirectException(ModStatus.CODEC.code, "buffer overflow");
            }
            final int needed = len + extra;
            if (needed <= buf.length) return;
            int next = buf.length;
            while (next < needed) {
                if (next >= (Integer.MAX_VALUE >>> 1)) {
                    next = needed;
                    break;
                }
                next = next << 1;
            }
            buf = Arrays.copyOf(buf, next);
        }

        public void putU8(int v) {
            ensure(1);
            buf[len++] = (byte) v;
        }

        public void putBool(boolean v) {
            putU8(v ? 1 : 0);
        }

        public void putU16(int v) {
            ensure(2);
            WireCodec.putU16(buf, len, v);
            len += 2;
        }

        public void putU32(int v) {
            ensure(4);
            WireCodec.putU32(buf, len, v);
            len += 4;
        }

        public void putI32(int v) {
            putU32(v);
        }

        public void putU64(long v) {
            putU32((int) v);
            putU32((int) (v >>> 32));
        }

        /** Encodes a non-negative {@code usize} as little-endian {@code u64}, rejecting negative values. */
        public void putUsize(long v) {
            if (v < 0L) {
                throw new DirectException(ModStatus.CODEC.code, "negative usize: " + v);
            }
            putU64(v);
        }

        public void putI64(long v) {
            putU64(v);
        }

        public void putF32(float v) {
            putU32(canonicalF32Bits(v));
        }

        public void putF64(double v) {
            putU64(canonicalF64Bits(v));
        }

        public void putRaw(byte[] data, int offset, int length) {
            ensure(length);
            System.arraycopy(data, offset, buf, len, length);
            len += length;
        }

        public void putBytes(byte[] data) {
            if (data.length > DEFAULT_MAX_BYTES) {
                throw new DirectException(ModStatus.CODEC.code, "bytes exceed 16 MiB cap");
            }
            putU32(data.length);
            putRaw(data, 0, data.length);
        }

        /** Length-prefixed strict UTF-8 of {@code s}, encoded once into the backing array. */
        public void putBytes(CharSequence s) {
            putStr(s);
        }

        public void putStr(CharSequence s) {
            final int units = s.length();
            if (units <= SINGLE_PASS_UNITS || (units <= DEFAULT_MAX_BYTES / 3 && 4 + units * 3 <= buf.length - len)) {
                // Room for the worst case: encode in one pass, then fill in the length.
                ensure(4 + units * 3);
                final int start = len + 4;
                final int end = Utf8.encode(s, buf, start);
                WireCodec.putU32(buf, len, end - start);
                len = end;
                return;
            }
            final int encodedLen = Utf8.encodedLength(s);
            if (encodedLen > DEFAULT_MAX_BYTES) {
                throw new DirectException(ModStatus.CODEC.code, "string exceeds 16 MiB cap");
            }
            ensure(4 + encodedLen);
            putU32(encodedLen);
            len = Utf8.encode(s, buf, len);
        }
    }

    public static final class Reader {
        private final byte[] data;
        private final ByteBuffer buf;
        private int pos;
        private final int end;
        private int depth;

        public Reader(byte[] data) {
            this(data, 0, data.length);
        }

        public Reader(byte[] data, int offset, int length) {
            if (offset < 0 || length < 0 || offset > data.length - length) {
                throw new DirectException(ModStatus.CODEC.code, "invalid reader slice bounds");
            }
            this.data = data;
            this.buf = null;
            this.pos = offset;
            this.end = offset + length;
            this.depth = 0;
        }

        /** Borrows a {@link ByteBuffer} (direct or heap) over {@code [position, limit)} with zero copy. */
        public Reader(ByteBuffer buf) {
            if (buf == null) {
                this.data = EMPTY_BYTES;
                this.buf = null;
                this.pos = 0;
                this.end = 0;
            } else if (buf.hasArray()) {
                this.data = buf.array();
                this.buf = null;
                this.pos = buf.arrayOffset() + buf.position();
                this.end = buf.arrayOffset() + buf.limit();
            } else {
                this.data = null;
                this.buf = buf;
                this.pos = buf.position();
                this.end = buf.limit();
            }
            this.depth = 0;
        }

        public int remaining() {
            return end - pos;
        }

        public void enterDepth() {
            if (depth >= DEFAULT_MAX_DEPTH) {
                throw new DirectException(ModStatus.CODEC.code, "wire nesting depth exceeded");
            }
            depth++;
        }

        public void leaveDepth() {
            if (depth > 0) depth--;
        }

        public void requireEnd() {
            if (pos != end) {
                throw new DirectException(ModStatus.CODEC.code, "trailing bytes: " + remaining());
            }
        }

        private void ensure(int n) {
            if (n < 0 || n > end - pos) {
                throw new DirectException(ModStatus.CODEC.code, "truncated wire payload");
            }
        }

        private int byteAt(int index) {
            return (data != null ? data[index] : buf.get(index)) & 0xFF;
        }

        public int readU8() {
            ensure(1);
            return byteAt(pos++);
        }

        public boolean readBool() {
            final int b = readU8();
            if (b == 0) return false;
            if (b == 1) return true;
            throw new DirectException(ModStatus.CODEC.code, "invalid bool byte: " + b);
        }

        public int readU16() {
            ensure(2);
            final int v = byteAt(pos) | (byteAt(pos + 1) << 8);
            pos += 2;
            return v;
        }

        public int readU32() {
            ensure(4);
            final int v =
                    byteAt(pos)
                            | (byteAt(pos + 1) << 8)
                            | (byteAt(pos + 2) << 16)
                            | (byteAt(pos + 3) << 24);
            pos += 4;
            return v;
        }

        public int readI32() {
            return readU32();
        }

        public long readU64() {
            final long lo = readU32() & 0xFFFFFFFFL;
            final long hi = readU32() & 0xFFFFFFFFL;
            return lo | (hi << 32);
        }

        public long readI64() {
            return readU64();
        }

        public float readF32() {
            return Float.intBitsToFloat(canonicalF32Bits(Float.intBitsToFloat(readU32())));
        }

        public double readF64() {
            return Double.longBitsToDouble(canonicalF64Bits(Double.longBitsToDouble(readU64())));
        }

        int peekU8() {
            ensure(1);
            return byteAt(pos);
        }

        byte[] readRawBytes(int n) {
            ensure(n);
            if (n == 0) return EMPTY_BYTES;
            final byte[] out;
            if (data != null) {
                out = Arrays.copyOfRange(data, pos, pos + n);
            } else {
                out = new byte[n];
                final ByteBuffer dup = buf.duplicate();
                ((java.nio.Buffer) dup).position(pos);
                dup.get(out);
            }
            pos += n;
            return out;
        }

        public byte[] readBytes() {
            final int n = readU32();
            if (n < 0 || n > DEFAULT_MAX_BYTES) {
                throw new DirectException(ModStatus.CODEC.code, "bytes exceed 16 MiB cap");
            }
            return readRawBytes(n);
        }

        public String readStr() {
            final int n = readU32();
            if (n < 0 || n > DEFAULT_MAX_BYTES) {
                throw new DirectException(ModStatus.CODEC.code, "string exceeds 16 MiB cap");
            }
            ensure(n);
            if (n == 0) return "";
            final String out;
            if (data != null) {
                if (!Utf8.isValid(data, pos, n)) {
                    throw new DirectException(ModStatus.CODEC.code, "invalid UTF-8 string");
                }
                out = new String(data, pos, n, StandardCharsets.UTF_8);
            } else {
                if (!Utf8.isValid(buf, pos, n)) {
                    throw new DirectException(ModStatus.CODEC.code, "invalid UTF-8 string");
                }
                final byte[] tmp = new byte[n];
                final ByteBuffer dup = buf.duplicate();
                ((java.nio.Buffer) dup).position(pos);
                dup.get(tmp);
                out = new String(tmp, StandardCharsets.UTF_8);
            }
            pos += n;
            return out;
        }
    }
}
