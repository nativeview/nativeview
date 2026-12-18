package io.github.nativeview.host;

import java.util.concurrent.atomic.AtomicLong;

/**
 * Shared {@link AutoCloseable} RAII handle wrapper for serializable {@code HybridType::Handle}
 * ({@code u64} on the wire, EXT-4).
 *
 * <p>Lock-free, zero per-call allocation: {@link #requireRawValue()} is a single atomic load.
 * Rejects both use-after-close and double-close with {@link DirectException} ({@code NULL_HANDLE}).
 */
public class NvHandle implements AutoCloseable {
    @FunctionalInterface
    public interface Closer {
        void close(long rawValue);
    }

    private final String typeName;
    private final AtomicLong raw;
    private volatile Closer closer;

    public NvHandle(String typeName, long rawValue, Closer closer) {
        this.typeName = typeName;
        this.raw = new AtomicLong(rawValue);
        this.closer = rawValue == 0L ? null : closer;
    }

    public final boolean isClosed() {
        return raw.get() == 0L;
    }

    /** Returns the non-zero handle ID without allocating, or throws {@code NULL_HANDLE} if closed. */
    public final long requireRawValue() {
        final long id = raw.get();
        if (id == 0L) {
            throw new DirectException(WireCodec.ModStatus.NULL_HANDLE.code, typeName + " already closed");
        }
        return id;
    }

    /** Atomically marks this handle closed and returns its raw ID (preventing double-close). */
    public final long takeRawValue() {
        final long id = raw.getAndSet(0L);
        if (id == 0L) {
            throw new DirectException(WireCodec.ModStatus.NULL_HANDLE.code, typeName + " already closed");
        }
        this.closer = null;
        return id;
    }

    /** Binds the closer invoked by {@link #close()}. */
    public final void bindCloser(Closer closer) {
        if (raw.get() != 0L) {
            this.closer = closer;
        }
    }

    @Override
    public final void close() {
        final long id = raw.getAndSet(0L);
        if (id == 0L) {
            throw new DirectException(WireCodec.ModStatus.NULL_HANDLE.code, typeName + " already closed");
        }
        final Closer fn = this.closer;
        this.closer = null;
        if (fn != null) {
            fn.close(id);
        }
    }
}
