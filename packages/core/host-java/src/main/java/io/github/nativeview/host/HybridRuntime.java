package io.github.nativeview.host;

import io.github.nativeview.host.generated.NvAbi;
import java.nio.Buffer;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.util.Arrays;
import java.util.Objects;
import java.util.concurrent.Executor;
import java.util.function.BooleanSupplier;
import java.util.function.Consumer;

/** Hybrid FFI prelude shared by every generated Java / Kotlin hybrid client. */
public final class HybridRuntime {
    private HybridRuntime() {}

    /** Status of a fallible hybrid FFI trampoline (Rust {@code NvHybridStatus}, {@code #[repr(i32)]}). */
    public enum HybridStatus {
        OK(0), ERR(1), INVALID_ARG(2), SCHEMA_MISMATCH(3), NULL_HANDLE(4);

        public final int code;

        HybridStatus(int code) {
            this.code = code;
        }

        /** Status for {@code code}, or {@code null} for an unknown code. */
        public static HybridStatus fromCode(int code) {
            for (HybridStatus s : values()) {
                if (s.code == code) return s;
            }
            return null;
        }
    }

    /** Status of {@code NvHostCallbacks::invoke} / {@code channel_publish} (Rust {@code NvHostStatus}). */
    public enum HostStatus {
        OK(NvAbi.HOST_OK),
        PENDING(NvAbi.HOST_PENDING),
        BUFFER_TOO_SMALL(NvAbi.HOST_BUFFER_TOO_SMALL),
        UNSUPPORTED(NvAbi.HOST_UNSUPPORTED),
        PERMISSION_DENIED(NvAbi.HOST_PERMISSION_DENIED),
        INVALID_ARG(NvAbi.HOST_INVALID_ARG),
        NOT_FOUND(NvAbi.HOST_NOT_FOUND),
        CANCELLED(NvAbi.HOST_CANCELLED),
        IO_ERROR(NvAbi.HOST_IO_ERROR),
        INTERNAL_ERROR(NvAbi.HOST_INTERNAL_ERROR),
        SCHEMA_MISMATCH(NvAbi.HOST_SCHEMA_MISMATCH);

        public final int code;

        HostStatus(int code) {
            this.code = code;
        }

        /** Status for {@code code}, or {@code null} for an unknown code. */
        public static HostStatus fromCode(int code) {
            for (HostStatus s : values()) {
                if (s.code == code) return s;
            }
            return null;
        }
    }

    /** A hybrid call failed: bad status, schema mismatch, or a remote error message. */
    public static final class HybridException extends RuntimeException {
        private static final long serialVersionUID = 1L;

        private final HybridStatus status;

        public HybridException(HybridStatus status, String detail) {
            super(status + ": " + detail);
            this.status = status;
        }

        public HybridStatus status() {
            return status;
        }
    }

    /** Shared zero-capacity direct buffer. */
    static final ByteBuffer EMPTY_DIRECT_BUFFER =
            ByteBuffer.allocateDirect(0).order(ByteOrder.LITTLE_ENDIAN);

    /**
     * Direct little-endian copy of {@code bytes[offset .. offset + length)} whose capacity is exactly
     * {@code length}: JNI glue that takes a single {@link ByteBuffer} reads its capacity, not its limit.
     */
    public static ByteBuffer directBuffer(byte[] bytes, int offset, int length) {
        if (length == 0) return EMPTY_DIRECT_BUFFER;
        final ByteBuffer b = ByteBuffer.allocateDirect(length).order(ByteOrder.LITTLE_ENDIAN).put(bytes, offset, length);
        // Through `Buffer`: `--release 11` would link the Java 9+ covariant `ByteBuffer.flip()`,
        // which older Android runtimes lack (`NoSuchMethodError`).
        final Buffer asBuffer = b;
        asBuffer.flip();
        return b;
    }

    public static ByteBuffer directBuffer(byte[] bytes) {
        return directBuffer(bytes, 0, bytes.length);
    }

    /**
     * Returns an {@link Executor} that runs tasks inline when {@code isCurrentThread} holds,
     * otherwise delegates them to {@code post}.
     */
    public static Executor sameThreadOrPost(BooleanSupplier isCurrentThread, Consumer<Runnable> post) {
        Objects.requireNonNull(isCurrentThread, "isCurrentThread");
        Objects.requireNonNull(post, "post");
        return runnable -> {
            if (isCurrentThread.getAsBoolean()) {
                runnable.run();
            } else {
                post.accept(runnable);
            }
        };
    }

    /** Throws {@code SCHEMA_MISMATCH} unless a peer's schema hash equals the generated one. */
    public static void checkSchema(Key64 expected, Key64 actual) {
        if (!expected.equals(actual)) {
            throw new HybridException(HybridStatus.SCHEMA_MISMATCH, "expected " + expected + ", got " + actual);
        }
    }

    /** Owned dynamic value in the compact {@code NvBinValue} encoding; always exactly one valid value. */
    public static final class DynamicValue {
        public static final DynamicValue NULL = new DynamicValue(new byte[] {0});

        private final byte[] bytes;

        private DynamicValue(byte[] bytes) {
            this.bytes = bytes;
        }

        /** Validated copy of {@code bytes}; throws {@link BinCodecException} when invalid. */
        public static DynamicValue of(byte[] bytes) {
            final byte[] copy = bytes.clone(); // validate the copy: the caller may still mutate `bytes`
            BinReader.validate(copy);
            return new DynamicValue(copy);
        }

        /** Validated copy of the next value of {@code r}; throws {@link BinCodecException} when invalid. */
        public static DynamicValue read(BinReader r) {
            return new DynamicValue(r.readCheckedValue());
        }

        /** Copy of the encoded bytes. */
        public byte[] bytes() {
            return bytes.clone();
        }

        /** Appends the encoded value to {@code w} (no intermediate copy). */
        public void writeTo(BinWriter w) {
            w.raw(bytes, 0, bytes.length);
        }

        /**
         * Encodes this value directly into {@code w} as a length-prefixed wire bytes field with
         * zero temporary buffers and a single copy.
         */
        public void writeWireTo(WireCodec.Writer w) {
            w.putBytes(bytes);
        }

        /**
         * Reads and validates a length-prefixed {@code NvBinValue} directly from {@code r} with a
         * single copy (zero copies and zero allocations for {@link #NULL}).
         */
        public static DynamicValue readWire(WireCodec.Reader r) {
            final int n = r.readU32();
            if (n < 0 || n > WireCodec.DEFAULT_MAX_BYTES) {
                throw new DirectException(WireCodec.ModStatus.CODEC.code, "bytes exceed 16 MiB cap");
            }
            if (n == 1 && r.remaining() >= 1 && r.peekU8() == 0) {
                r.readU8();
                return NULL;
            }
            final byte[] raw = r.readRawBytes(n);
            BinReader.validate(raw);
            return new DynamicValue(raw);
        }

        /** Direct buffer of the encoded bytes, for a JNI argument. */
        public ByteBuffer toDirectBuffer() {
            return directBuffer(bytes);
        }

        public BinTag tag() {
            return BinTag.fromCode(bytes[0] & 0xFF);
        }

        public boolean isNull() {
            return tag() == BinTag.NULL;
        }

        public BinReader reader() {
            return new BinReader(bytes);
        }

        @Override
        public boolean equals(Object other) {
            return other instanceof DynamicValue && Arrays.equals(((DynamicValue) other).bytes, bytes);
        }

        @Override
        public int hashCode() {
            return Arrays.hashCode(bytes);
        }
    }
}
