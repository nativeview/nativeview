package dev.nve.host;

import java.nio.ByteBuffer;
import java.nio.charset.StandardCharsets;
import java.util.Arrays;

/**
 * Positional little-endian binary codec ({@link Writer} / {@link Reader}) bit-identical to Rust
 * {@code nve-codec} ({@code ByteWriter} / {@code ByteReader}), plus {@link ModStatus} and
 * {@link DirectException} for Direct-First Hybrid FFI Kotlin/Java hosts.
 */
public final class WireCodec {
    private WireCodec() {}

    /** Signed status codes of Direct-First Hybrid FFI (Rust {@code NveModStatus}, {@code #[repr(i32)]}). */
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
    }

    /** Exception raised by generated Kotlin/Java Direct-First FFI clients and wire codecs. */
    public static final class DirectException extends RuntimeException {
        private static final long serialVersionUID = 1L;
        private final int statusCode;

        public DirectException(int statusCode, String message) {
            super(message);
            this.statusCode = statusCode;
        }

        public int statusCode() {
            return statusCode;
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

    public static final class Writer {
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

        public ByteBuffer toDirectBuffer() {
            return HybridRuntime.directBuffer(buf, 0, len);
        }

        private void ensure(int extra) {
            if (extra < 0) throw new DirectException(ModStatus.CODEC.code, "negative write size");
            final int needed = len + extra;
            if (needed < 0) throw new DirectException(ModStatus.CODEC.code, "buffer overflow");
            if (needed <= buf.length) return;
            int next = buf.length;
            while (next < needed) {
                next = Math.max(needed, next << 1);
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
            buf[len++] = (byte) v;
            buf[len++] = (byte) (v >>> 8);
        }

        public void putU32(int v) {
            ensure(4);
            buf[len++] = (byte) v;
            buf[len++] = (byte) (v >>> 8);
            buf[len++] = (byte) (v >>> 16);
            buf[len++] = (byte) (v >>> 24);
        }

        public void putI32(int v) {
            putU32(v);
        }

        public void putU64(long v) {
            putU32((int) v);
            putU32((int) (v >>> 32));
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
            putU32(data.length);
            putRaw(data, 0, data.length);
        }

        public void putStr(CharSequence s) {
            final int encodedLen = Utf8.encodedLength(s);
            ensure(4 + encodedLen);
            putU32(encodedLen);
            len = Utf8.encode(s, buf, len);
        }
    }

    public static final class Reader {
        private final byte[] data;
        private int pos;

        public Reader(byte[] data) {
            this.data = data;
            this.pos = 0;
        }

        public int remaining() {
            return data.length - pos;
        }

        public void requireEnd() {
            if (pos != data.length) {
                throw new DirectException(ModStatus.CODEC.code, "trailing bytes: " + remaining());
            }
        }

        private void ensure(int n) {
            if (n < 0 || n > data.length - pos) {
                throw new DirectException(ModStatus.CODEC.code, "truncated wire payload");
            }
        }

        public int readU8() {
            ensure(1);
            return data[pos++] & 0xFF;
        }

        public boolean readBool() {
            final int b = readU8();
            if (b == 0) return false;
            if (b == 1) return true;
            throw new DirectException(ModStatus.CODEC.code, "invalid bool byte: " + b);
        }

        public int readU16() {
            ensure(2);
            final int v = (data[pos] & 0xFF) | ((data[pos + 1] & 0xFF) << 8);
            pos += 2;
            return v;
        }

        public int readU32() {
            ensure(4);
            final int v =
                    (data[pos] & 0xFF)
                            | ((data[pos + 1] & 0xFF) << 8)
                            | ((data[pos + 2] & 0xFF) << 16)
                            | ((data[pos + 3] & 0xFF) << 24);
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

        public byte[] readBytes() {
            final int n = readU32();
            ensure(n);
            final byte[] out = Arrays.copyOfRange(data, pos, pos + n);
            pos += n;
            return out;
        }

        public String readStr() {
            final int n = readU32();
            ensure(n);
            if (!Utf8.isValid(data, pos, n)) {
                throw new DirectException(ModStatus.CODEC.code, "invalid UTF-8 string");
            }
            final String out = new String(data, pos, n, StandardCharsets.UTF_8);
            pos += n;
            return out;
        }
    }
}
