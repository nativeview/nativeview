package dev.nve.host;

import dev.nve.host.generated.NveAbi;
import java.nio.ByteBuffer;
import java.nio.charset.StandardCharsets;
import java.util.Arrays;
import java.util.concurrent.atomic.AtomicInteger;

/**
 * Positional little-endian binary codec ({@link Writer} / {@link Reader}) bit-identical to Rust
 * {@code nve-codec} ({@code ByteWriter} / {@code ByteReader}), plus {@link ModStatus},
 * {@link DirectException}, and Phase 5 {@code #[batchable]} command-buffer helpers for Kotlin/Java hosts.
 */
public final class WireCodec {
    private WireCodec() {}

    /** Hard DoS caps matching Rust {@code nve-codec} ({@code DEFAULT_MAX_BYTES/ITEMS/DEPTH}). */
    public static final int DEFAULT_MAX_BYTES = 16 * 1024 * 1024;
    public static final int DEFAULT_MAX_ITEMS = 65_536;
    public static final int DEFAULT_MAX_DEPTH = 64;

    private static final AtomicInteger NEXT_BATCH_GEN = new AtomicInteger(1);

    /** Allocates a process-unique non-zero batch generation token ({@code 0} is skipped on wrap). */
    public static int nextBatchGen() {
        for (;;) {
            final int g = NEXT_BATCH_GEN.getAndIncrement();
            if (g != 0) return g;
        }
    }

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

        /** Validates {@code code} as an exact {@code NveModStatus} discriminant, throwing CODEC on unknown values. */
        public static ModStatus decodeCode(int code) {
            for (ModStatus s : values()) {
                if (s.code == code) return s;
            }
            throw new DirectException(CODEC.code, "invalid ModStatus discriminant: " + code);
        }
    }

    /** Returns {@code true} for protocol-level batch failure codes ({@code Codec/SchemaMismatch/NullHandle/InternalError}). */
    public static boolean isBatchProtocolStatus(int statusCode) {
        return statusCode == ModStatus.CODEC.code
                || statusCode == ModStatus.SCHEMA_MISMATCH.code
                || statusCode == ModStatus.NULL_HANDLE.code
                || statusCode == ModStatus.INTERNAL_ERROR.code;
    }

    /** Exception raised by generated Kotlin/Java Direct-First FFI clients and wire codecs. */
    public static class DirectException extends RuntimeException {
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

    /** Lossless fail-fast exception raised by generated Kotlin/Java {@code #[batchable]} clients and reply readers. */
    public static final class BatchException extends DirectException {
        private static final long serialVersionUID = 1L;
        private final Integer opIndex;
        private final boolean wrongBatch;

        public BatchException(int statusCode, Integer opIndex, String message, boolean wrongBatch) {
            super(statusCode, message);
            this.opIndex = opIndex;
            this.wrongBatch = wrongBatch;
        }

        public BatchException(int statusCode, Integer opIndex, String message) {
            this(statusCode, opIndex, message, false);
        }

        public Integer opIndex() {
            return opIndex;
        }

        public boolean isWrongBatch() {
            return wrongBatch;
        }
    }

    @FunctionalInterface
    public interface BatchReplyDecoder<T> {
        T decode(Reader reader);
    }

    @FunctionalInterface
    public interface BatchReplyEncoder {
        void encode(Writer writer);
    }

    /** Typed handle indexing one non-void reply inside a {@link BatchReplyTable}. */
    public static final class BatchReplyToken<T> {
        public final int replyIdx;
        public final int batchGen;
        public final int expectedOpcode;
        final BatchReplyDecoder<T> decode;

        public BatchReplyToken(int replyIdx, int batchGen, int expectedOpcode, BatchReplyDecoder<T> decode) {
            this.replyIdx = replyIdx;
            this.batchGen = batchGen;
            this.expectedOpcode = expectedOpcode;
            this.decode = decode;
        }
    }

    private static int readLeU32At(byte[] bytes, int offset) {
        return (bytes[offset] & 0xFF)
                | ((bytes[offset + 1] & 0xFF) << 8)
                | ((bytes[offset + 2] & 0xFF) << 16)
                | ((bytes[offset + 3] & 0xFF) << 24);
    }

    /** Validated trailer-indexed batch reply buffer supporting O(1) typed random-access reads. */
    public static final class BatchReplyTable {
        private static final byte[] EMPTY_BYTES = new byte[0];

        private final byte[] bytes;
        private final int trailerStart;
        private final int replyCount;
        private final int batchGen;

        private BatchReplyTable(byte[] bytes, int trailerStart, int replyCount, int batchGen) {
            this.bytes = bytes;
            this.trailerStart = trailerStart;
            this.replyCount = replyCount;
            this.batchGen = batchGen;
        }

        public static BatchReplyTable empty(int batchGen) {
            return new BatchReplyTable(EMPTY_BYTES, 0, 0, batchGen);
        }

        public static BatchReplyTable parse(byte[] bytes, int batchGen, int expectedReplies) {
            if (bytes.length > NveAbi.DIRECT_BATCH_MAX_BYTES) {
                throw new BatchException(ModStatus.CODEC.code, null, "batch reply buffer exceeds max bytes", false);
            }
            if (bytes.length == 0) {
                if (expectedReplies == 0) return empty(batchGen);
                throw new BatchException(ModStatus.CODEC.code, null, "missing batch reply trailer", false);
            }
            if (expectedReplies <= 0 || bytes.length < 12) {
                throw new BatchException(ModStatus.CODEC.code, null, "unexpected or truncated batch reply buffer", false);
            }
            final int replyCount = readLeU32At(bytes, bytes.length - 4);
            if (replyCount <= 0
                    || replyCount > NveAbi.DIRECT_BATCH_MAX_OPS
                    || replyCount != expectedReplies) {
                throw new BatchException(ModStatus.CODEC.code, null, "batch reply count mismatch", false);
            }
            final int trailerBytes = (replyCount + 2) * 4;
            if (trailerBytes > bytes.length) {
                throw new BatchException(ModStatus.CODEC.code, null, "batch reply trailer exceeds buffer", false);
            }
            final int trailerStart = bytes.length - trailerBytes;
            if (readLeU32At(bytes, trailerStart) != 0) {
                throw new BatchException(ModStatus.CODEC.code, null, "invalid initial batch reply offset", false);
            }
            long prev = 0L;
            for (int i = 0; i < replyCount; i++) {
                final long next = Integer.toUnsignedLong(readLeU32At(bytes, trailerStart + (i + 1) * 4));
                if (next < prev + 2L || next > (long) trailerStart) {
                    throw new BatchException(ModStatus.CODEC.code, null, "non-monotonic batch reply offset", false);
                }
                prev = next;
            }
            if (prev != (long) trailerStart) {
                throw new BatchException(ModStatus.CODEC.code, null, "batch reply end offset mismatch", false);
            }
            return new BatchReplyTable(bytes, trailerStart, replyCount, batchGen);
        }

        public int size() {
            return replyCount;
        }

        public boolean isEmpty() {
            return replyCount == 0;
        }

        public int batchGen() {
            return batchGen;
        }

        public byte[] rawBytes() {
            return bytes;
        }

        public <T> T read(BatchReplyToken<T> tok) {
            if (tok.batchGen != this.batchGen) {
                throw new BatchException(ModStatus.CODEC.code, null, "batch reply token does not match this batch", true);
            }
            if (tok.replyIdx < 0 || tok.replyIdx >= this.replyCount || tok.decode == null) {
                throw new BatchException(ModStatus.CODEC.code, null, "batch reply token out of bounds", false);
            }
            final int start = readLeU32At(bytes, trailerStart + tok.replyIdx * 4);
            final int end = readLeU32At(bytes, trailerStart + (tok.replyIdx + 1) * 4);
            if (start < 0 || end < start || end > trailerStart) {
                throw new BatchException(ModStatus.CODEC.code, null, "corrupt batch reply offset slot", false);
            }
            final Reader r = new Reader(bytes, start, end - start);
            final int opcode;
            try {
                opcode = r.readU16();
            } catch (DirectException e) {
                throw new BatchException(ModStatus.CODEC.code, null, "truncated batch reply opcode", false);
            }
            if (opcode != tok.expectedOpcode) {
                throw new BatchException(ModStatus.CODEC.code, null, "batch reply opcode mismatch", false);
            }
            try {
                final T val = tok.decode.decode(r);
                r.requireEnd();
                return val;
            } catch (BatchException e) {
                throw e;
            } catch (RuntimeException e) {
                throw new BatchException(ModStatus.CODEC.code, null, "batch reply payload decode failed: " + e.getMessage(), false);
            }
        }

        public <T> T get(BatchReplyToken<T> tok) {
            return read(tok);
        }
    }

    /** Single-pass trailer-indexed batch reply encoder for Kotlin/Java hosts. */
    public static final class BatchReplyWriter {
        private final Writer writer;
        private int[] offsets = new int[16];
        private int count = 0;
        private boolean finished = false;
        private boolean failed = false;
        private final int prefixLen;

        public BatchReplyWriter() {
            this(false);
        }

        /** When {@code withOkPrefix} is true, byte 0 is pre-populated with {@code 0} for 1-pass framed replies. */
        public BatchReplyWriter(boolean withOkPrefix) {
            this.writer = new Writer(256);
            if (withOkPrefix) {
                this.writer.putU8(0);
                this.prefixLen = 1;
            } else {
                this.prefixLen = 0;
            }
        }

        public int replyCount() {
            return count;
        }

        public void writeReply(int opcode, BatchReplyEncoder encode) {
            if (failed || finished || count >= NveAbi.DIRECT_BATCH_MAX_OPS) {
                failed = true;
                throw new BatchException(ModStatus.CODEC.code, null, "batch reply overflow", false);
            }
            final int payloadLen = writer.size() - prefixLen;
            if (payloadLen > NveAbi.DIRECT_BATCH_MAX_BYTES) {
                failed = true;
                throw new BatchException(ModStatus.CODEC.code, null, "batch reply exceeds max bytes", false);
            }
            if (count == offsets.length) {
                offsets = Arrays.copyOf(offsets, offsets.length << 1);
            }
            offsets[count++] = payloadLen;
            writer.putU16(opcode);
            try {
                encode.encode(writer);
            } catch (RuntimeException e) {
                failed = true;
                throw e;
            }
            if (writer.size() - prefixLen > NveAbi.DIRECT_BATCH_MAX_BYTES) {
                failed = true;
                throw new BatchException(ModStatus.CODEC.code, null, "batch reply exceeds max bytes", false);
            }
        }

        public byte[] finish() {
            if (failed) {
                throw new BatchException(ModStatus.CODEC.code, null, "batch reply writer poisoned", false);
            }
            if (!finished) {
                finished = true;
                if (count > 0) {
                    final int trailerStart = writer.size() - prefixLen;
                    final int trailerBytes = (count + 2) * 4;
                    if (trailerStart > NveAbi.DIRECT_BATCH_MAX_BYTES
                            || trailerBytes > NveAbi.DIRECT_BATCH_MAX_BYTES - trailerStart) {
                        failed = true;
                        throw new BatchException(ModStatus.CODEC.code, null, "batch reply trailer exceeds max bytes", false);
                    }
                    for (int i = 0; i < count; i++) {
                        writer.putU32(offsets[i]);
                    }
                    writer.putU32(trailerStart);
                    writer.putU32(count);
                }
            }
            return writer.toByteArray();
        }
    }

    /** Parsed 16-byte batch header result. */
    public static final class BatchHeader {
        public final int opCount;
        public final Reader reader;

        public BatchHeader(int opCount, Reader reader) {
            this.opCount = opCount;
            this.reader = reader;
        }
    }

    /** Writes the 16-byte {@code #[batchable]} command-buffer header. */
    public static void writeBatchHeader(Writer w, int opCount, long schemaHash) {
        w.putU8(NveAbi.DIRECT_BATCH_VERSION);
        w.putU8(0);
        w.putU16(0);
        w.putU32(opCount);
        w.putU64(schemaHash);
    }

    /** Validates and parses the 16-byte {@code #[batchable]} command-buffer header. */
    public static BatchHeader readBatchHeader(byte[] cmds, long expectedSchemaHash) {
        if (cmds.length > NveAbi.DIRECT_BATCH_MAX_BYTES) {
            throw new BatchException(ModStatus.CODEC.code, null, "batch exceeds max bytes", false);
        }
        if (cmds.length == 0) {
            return new BatchHeader(0, new Reader(cmds));
        }
        if (cmds.length < NveAbi.DIRECT_BATCH_HEADER_SIZE) {
            throw new BatchException(ModStatus.CODEC.code, null, "truncated batch header", false);
        }
        final Reader r = new Reader(cmds);
        final int version = r.readU8();
        final int flags = r.readU8();
        final int reserved = r.readU16();
        final int opCount = r.readU32();
        final long schemaHash = r.readU64();
        if (version != NveAbi.DIRECT_BATCH_VERSION || flags != 0 || reserved != 0) {
            throw new BatchException(ModStatus.CODEC.code, null, "invalid batch header", false);
        }
        if (schemaHash != expectedSchemaHash) {
            throw new BatchException(ModStatus.SCHEMA_MISMATCH.code, null, "batch schema hash mismatch", false);
        }
        if (opCount < 0 || opCount > NveAbi.DIRECT_BATCH_MAX_OPS) {
            throw new BatchException(ModStatus.CODEC.code, null, "invalid batch op count", false);
        }
        if ((long) opCount * 2L > (long) r.remaining()) {
            throw new BatchException(ModStatus.CODEC.code, null, "batch op count exceeds payload", false);
        }
        if (opCount == 0 && r.remaining() != 0) {
            throw new BatchException(ModStatus.CODEC.code, null, "trailing bytes on empty batch", false);
        }
        return new BatchHeader(opCount, r);
    }

    /** Encodes a 1-byte-tagged batch failure frame {@code [1, failedOp: u32, status: i32, (errStr)?]}. */
    public static byte[] encodeBatchErrFrame(int failedOp, int status, String errMsg) {
        final Writer w = new Writer(errMsg != null ? 16 + errMsg.length() : 16);
        w.putU8(1);
        w.putU32(failedOp);
        w.putI32(status);
        if (errMsg != null) {
            try {
                w.putStr(errMsg);
            } catch (RuntimeException ignored) {
                // Fallback to status-only frame if exception message had invalid UTF-16 surrogates.
            }
        }
        return w.toByteArray();
    }

    /** Decodes a 1-byte-tagged batch frame {@code [0, replies...]} or throws {@link BatchException} on {@code [1, ...]}. */
    public static byte[] decodeBatchFrame(byte[] frame, boolean hasStringErr) {
        if (frame == null || frame.length == 0) {
            throw new BatchException(ModStatus.CODEC.code, null, "empty batch reply frame", false);
        }
        final int tag = frame[0] & 0xFF;
        if (tag == 0) {
            if (frame.length == 1) return new byte[0];
            return Arrays.copyOfRange(frame, 1, frame.length);
        }
        if (tag == 1) {
            final Reader r = new Reader(frame, 1, frame.length - 1);
            final int failedOp;
            final int status;
            final String msg;
            try {
                failedOp = r.readU32();
                status = r.readI32();
                if (hasStringErr && r.remaining() > 0) {
                    msg = r.readStr();
                } else {
                    msg = "direct batch failed (" + status + ")";
                }
                r.requireEnd();
            } catch (RuntimeException e) {
                throw new BatchException(ModStatus.CODEC.code, null, "malformed batch error frame", false);
            }
            if (status >= 0) {
                throw new BatchException(ModStatus.CODEC.code, null, "invalid non-negative batch error status", false);
            }
            final Integer opIndex = failedOp == NveAbi.DIRECT_BATCH_NO_OP_INDEX ? null : Integer.valueOf(failedOp);
            throw new BatchException(status, opIndex, msg, false);
        }
        throw new BatchException(ModStatus.CODEC.code, null, "invalid batch reply frame tag: " + tag, false);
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
            buf[offset] = (byte) v;
            buf[offset + 1] = (byte) (v >>> 8);
            buf[offset + 2] = (byte) (v >>> 16);
            buf[offset + 3] = (byte) (v >>> 24);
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
            if (data.length > DEFAULT_MAX_BYTES) {
                throw new DirectException(ModStatus.CODEC.code, "bytes exceed 16 MiB cap");
            }
            putU32(data.length);
            putRaw(data, 0, data.length);
        }

        public void putStr(CharSequence s) {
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
            this.pos = offset;
            this.end = offset + length;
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
            if (n < 0 || n > DEFAULT_MAX_BYTES) {
                throw new DirectException(ModStatus.CODEC.code, "bytes exceed 16 MiB cap");
            }
            ensure(n);
            final byte[] out = Arrays.copyOfRange(data, pos, pos + n);
            pos += n;
            return out;
        }

        public String readStr() {
            final int n = readU32();
            if (n < 0 || n > DEFAULT_MAX_BYTES) {
                throw new DirectException(ModStatus.CODEC.code, "string exceeds 16 MiB cap");
            }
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
