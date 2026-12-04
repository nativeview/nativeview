package io.github.nativeview.host;

import io.github.nativeview.host.generated.NvAbi;
import java.util.Arrays;
import java.util.concurrent.atomic.AtomicInteger;

/**
 * Phase 5 {@code #[batchable]} command-buffer runtime helpers for Kotlin/Java hosts
 * (generation tokens, reply table/writer, header validation, and 1-byte-tagged error frames).
 */
public final class BatchRuntime {
    private BatchRuntime() {}

    private static final AtomicInteger NEXT_BATCH_GEN = new AtomicInteger(1);

    /** Allocates a process-unique non-zero batch generation token ({@code 0} is skipped on wrap). */
    public static int nextBatchGen() {
        for (;;) {
            final int g = NEXT_BATCH_GEN.getAndIncrement();
            if (g != 0) return g;
        }
    }

    /** Returns {@code true} for protocol-level batch failure codes ({@code Codec/SchemaMismatch/NullHandle/InternalError}). */
    public static boolean isBatchProtocolStatus(int statusCode) {
        return statusCode == WireCodec.ModStatus.CODEC.code
                || statusCode == WireCodec.ModStatus.SCHEMA_MISMATCH.code
                || statusCode == WireCodec.ModStatus.NULL_HANDLE.code
                || statusCode == WireCodec.ModStatus.INTERNAL_ERROR.code;
    }

    /** Lossless fail-fast exception raised by generated Kotlin/Java {@code #[batchable]} clients and reply readers. */
    public static final class BatchException extends WireCodec.DirectException {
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

        /** Strips any op-level index for batch-lifecycle failures ({@code beginBatch}/{@code endBatch}, Patch D.2). */
        public BatchException withoutOpIndex() {
            if (opIndex == null) return this;
            return new BatchException(statusCode(), null, getMessage(), wrongBatch);
        }
    }

    @FunctionalInterface
    public interface BatchReplyDecoder<T> {
        T decode(WireCodec.Reader reader);
    }

    @FunctionalInterface
    public interface BatchReplyEncoder {
        void encode(WireCodec.Writer writer);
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
            if (bytes.length > NvAbi.DIRECT_BATCH_MAX_BYTES) {
                throw new BatchException(WireCodec.ModStatus.CODEC.code, null, "batch reply buffer exceeds max bytes", false);
            }
            if (bytes.length == 0) {
                if (expectedReplies == 0) return empty(batchGen);
                throw new BatchException(WireCodec.ModStatus.CODEC.code, null, "missing batch reply trailer", false);
            }
            if (expectedReplies <= 0 || bytes.length < 12) {
                throw new BatchException(WireCodec.ModStatus.CODEC.code, null, "unexpected or truncated batch reply buffer", false);
            }
            final int replyCount = readLeU32At(bytes, bytes.length - 4);
            if (replyCount <= 0
                    || replyCount > NvAbi.DIRECT_BATCH_MAX_OPS
                    || replyCount != expectedReplies) {
                throw new BatchException(WireCodec.ModStatus.CODEC.code, null, "batch reply count mismatch", false);
            }
            final int trailerBytes = (replyCount + 2) * 4;
            if (trailerBytes > bytes.length) {
                throw new BatchException(WireCodec.ModStatus.CODEC.code, null, "batch reply trailer exceeds buffer", false);
            }
            final int trailerStart = bytes.length - trailerBytes;
            if (readLeU32At(bytes, trailerStart) != 0) {
                throw new BatchException(WireCodec.ModStatus.CODEC.code, null, "invalid initial batch reply offset", false);
            }
            long prev = 0L;
            for (int i = 0; i < replyCount; i++) {
                final long next = Integer.toUnsignedLong(readLeU32At(bytes, trailerStart + (i + 1) * 4));
                if (next < prev + 2L || next > (long) trailerStart) {
                    throw new BatchException(WireCodec.ModStatus.CODEC.code, null, "non-monotonic batch reply offset", false);
                }
                prev = next;
            }
            if (prev != (long) trailerStart) {
                throw new BatchException(WireCodec.ModStatus.CODEC.code, null, "batch reply end offset mismatch", false);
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
                throw new BatchException(WireCodec.ModStatus.CODEC.code, null, "batch reply token does not match this batch", true);
            }
            if (tok.replyIdx < 0 || tok.replyIdx >= this.replyCount || tok.decode == null) {
                throw new BatchException(WireCodec.ModStatus.CODEC.code, null, "batch reply token out of bounds", false);
            }
            final int start = readLeU32At(bytes, trailerStart + tok.replyIdx * 4);
            final int end = readLeU32At(bytes, trailerStart + (tok.replyIdx + 1) * 4);
            if (start < 0 || end < start || end > trailerStart) {
                throw new BatchException(WireCodec.ModStatus.CODEC.code, null, "corrupt batch reply offset slot", false);
            }
            final WireCodec.Reader r = new WireCodec.Reader(bytes, start, end - start);
            final int opcode;
            try {
                opcode = r.readU16();
            } catch (WireCodec.DirectException e) {
                throw new BatchException(WireCodec.ModStatus.CODEC.code, null, "truncated batch reply opcode", false);
            }
            if (opcode != tok.expectedOpcode) {
                throw new BatchException(WireCodec.ModStatus.CODEC.code, null, "batch reply opcode mismatch", false);
            }
            try {
                final T val = tok.decode.decode(r);
                r.requireEnd();
                return val;
            } catch (BatchException e) {
                throw e;
            } catch (RuntimeException e) {
                throw new BatchException(WireCodec.ModStatus.CODEC.code, null, "batch reply payload decode failed: " + e.getMessage(), false);
            }
        }

        public <T> T get(BatchReplyToken<T> tok) {
            return read(tok);
        }
    }

    /** Single-pass trailer-indexed batch reply encoder for Kotlin/Java hosts. */
    public static final class BatchReplyWriter {
        private final WireCodec.Writer writer;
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
            this.writer = new WireCodec.Writer(256);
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
            if (failed || finished || count >= NvAbi.DIRECT_BATCH_MAX_OPS) {
                failed = true;
                throw new BatchException(WireCodec.ModStatus.CODEC.code, null, "batch reply overflow", false);
            }
            final int payloadLen = writer.size() - prefixLen;
            if (payloadLen > NvAbi.DIRECT_BATCH_MAX_BYTES) {
                failed = true;
                throw new BatchException(WireCodec.ModStatus.CODEC.code, null, "batch reply exceeds max bytes", false);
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
            if (writer.size() - prefixLen > NvAbi.DIRECT_BATCH_MAX_BYTES) {
                failed = true;
                throw new BatchException(WireCodec.ModStatus.CODEC.code, null, "batch reply exceeds max bytes", false);
            }
        }

        public byte[] finish() {
            if (failed) {
                throw new BatchException(WireCodec.ModStatus.CODEC.code, null, "batch reply writer poisoned", false);
            }
            if (!finished) {
                finished = true;
                if (count > 0) {
                    final int trailerStart = writer.size() - prefixLen;
                    final int trailerBytes = (count + 2) * 4;
                    if (trailerStart > NvAbi.DIRECT_BATCH_MAX_BYTES
                            || trailerBytes > NvAbi.DIRECT_BATCH_MAX_BYTES - trailerStart) {
                        failed = true;
                        throw new BatchException(WireCodec.ModStatus.CODEC.code, null, "batch reply trailer exceeds max bytes", false);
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
        public final WireCodec.Reader reader;

        public BatchHeader(int opCount, WireCodec.Reader reader) {
            this.opCount = opCount;
            this.reader = reader;
        }
    }

    /** Writes the 16-byte {@code #[batchable]} command-buffer header. */
    public static void writeBatchHeader(WireCodec.Writer w, int opCount, long schemaHash) {
        w.putU8(NvAbi.DIRECT_BATCH_VERSION);
        w.putU8(0);
        w.putU16(0);
        w.putU32(opCount);
        w.putU64(schemaHash);
    }

    /** Validates and parses the 16-byte {@code #[batchable]} command-buffer header. */
    public static BatchHeader readBatchHeader(byte[] cmds, long expectedSchemaHash) {
        if (cmds.length > NvAbi.DIRECT_BATCH_MAX_BYTES) {
            throw new BatchException(WireCodec.ModStatus.CODEC.code, null, "batch exceeds max bytes", false);
        }
        if (cmds.length == 0) {
            return new BatchHeader(0, new WireCodec.Reader(cmds));
        }
        if (cmds.length < NvAbi.DIRECT_BATCH_HEADER_SIZE) {
            throw new BatchException(WireCodec.ModStatus.CODEC.code, null, "truncated batch header", false);
        }
        final WireCodec.Reader r = new WireCodec.Reader(cmds);
        final int version = r.readU8();
        final int flags = r.readU8();
        final int reserved = r.readU16();
        final int opCount = r.readU32();
        final long schemaHash = r.readU64();
        if (version != NvAbi.DIRECT_BATCH_VERSION || flags != 0 || reserved != 0) {
            throw new BatchException(WireCodec.ModStatus.CODEC.code, null, "invalid batch header", false);
        }
        if (schemaHash != expectedSchemaHash) {
            throw new BatchException(WireCodec.ModStatus.SCHEMA_MISMATCH.code, null, "batch schema hash mismatch", false);
        }
        if (opCount < 0 || opCount > NvAbi.DIRECT_BATCH_MAX_OPS) {
            throw new BatchException(WireCodec.ModStatus.CODEC.code, null, "invalid batch op count", false);
        }
        if ((long) opCount * 2L > (long) r.remaining()) {
            throw new BatchException(WireCodec.ModStatus.CODEC.code, null, "batch op count exceeds payload", false);
        }
        if (opCount == 0 && r.remaining() != 0) {
            throw new BatchException(WireCodec.ModStatus.CODEC.code, null, "trailing bytes on empty batch", false);
        }
        return new BatchHeader(opCount, r);
    }

    /** Encodes a 1-byte-tagged batch failure frame {@code [1, failedOp: u32, status: i32, (errStr)?]}. */
    public static byte[] encodeBatchErrFrame(int failedOp, int status, String errMsg) {
        final WireCodec.Writer w = new WireCodec.Writer(errMsg != null ? 16 + errMsg.length() : 16);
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
            throw new BatchException(WireCodec.ModStatus.CODEC.code, null, "empty batch reply frame", false);
        }
        final int tag = frame[0] & 0xFF;
        if (tag == 0) {
            if (frame.length == 1) return new byte[0];
            return Arrays.copyOfRange(frame, 1, frame.length);
        }
        if (tag == 1) {
            final WireCodec.Reader r = new WireCodec.Reader(frame, 1, frame.length - 1);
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
                throw new BatchException(WireCodec.ModStatus.CODEC.code, null, "malformed batch error frame", false);
            }
            if (status >= 0) {
                throw new BatchException(WireCodec.ModStatus.CODEC.code, null, "invalid non-negative batch error status", false);
            }
            final Integer opIndex = failedOp == NvAbi.DIRECT_BATCH_NO_OP_INDEX ? null : Integer.valueOf(failedOp);
            throw new BatchException(status, opIndex, msg, false);
        }
        throw new BatchException(WireCodec.ModStatus.CODEC.code, null, "invalid batch reply frame tag: " + tag, false);
    }
}
