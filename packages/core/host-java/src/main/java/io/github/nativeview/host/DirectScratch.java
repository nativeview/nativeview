package io.github.nativeview.host;

import java.nio.Buffer;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;

/**
 * An owner-thread reusable direct staging buffer for {@link RuntimeSurface} and
 * {@link DirectArgs}. Oversized spikes ({@code > MAX_RETAINED_BYTES}) use a
 * one-shot direct buffer so the retained off-heap scratch stays bounded.
 */
final class DirectScratch {
    /** Largest direct scratch buffer retained across calls. */
    static final int MAX_RETAINED_BYTES = 64 * 1024;

    private ByteBuffer scratch;

    private ByteBuffer ensureRetained(int needed) {
        if (scratch != null && scratch.capacity() > MAX_RETAINED_BYTES) scratch = null;
        if (scratch == null || scratch.capacity() < needed) {
            int cap = 256;
            while (cap < needed) cap *= 2;
            scratch = ByteBuffer.allocateDirect(cap).order(ByteOrder.LITTLE_ENDIAN);
        }
        return scratch;
    }

    /** {@code bytes} copied into direct memory at {@code [0..length)}; {@code null} for empty. */
    ByteBuffer of(byte[] bytes) {
        if (bytes == null || bytes.length == 0) return null;
        return of(bytes, 0, bytes.length);
    }

    /** {@code bytes[offset .. offset + length)} copied into direct memory at {@code [0..length)}; {@code null} for empty. */
    ByteBuffer of(byte[] bytes, int offset, int length) {
        if (bytes == null || length == 0) return null;
        if (length > MAX_RETAINED_BYTES) return HybridRuntime.directBuffer(bytes, offset, length);
        final ByteBuffer b = ensureRetained(length);
        ((Buffer) b).clear();
        b.put(bytes, offset, length);
        ((Buffer) b).flip();
        return b;
    }

    /** Strict UTF-8 of {@code s}, encoded once into direct memory at {@code [0..limit)}; {@code null} for empty. */
    ByteBuffer of(CharSequence s) {
        final int units = s.length();
        if (units == 0) return null;
        final ByteBuffer b;
        if (units <= MAX_RETAINED_BYTES / 3) {
            b = ensureRetained(units * 3); // room for the worst case: one pass
        } else {
            final int length = Utf8.encodedLength(s);
            b = length > MAX_RETAINED_BYTES
                    ? ByteBuffer.allocateDirect(length).order(ByteOrder.LITTLE_ENDIAN)
                    : ensureRetained(length);
        }
        ((Buffer) b).clear();
        ((Buffer) b).limit(Utf8.encode(s, b, 0));
        return b;
    }
}
