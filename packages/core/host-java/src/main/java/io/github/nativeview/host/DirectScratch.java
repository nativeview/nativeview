package io.github.nativeview.host;

import java.nio.Buffer;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;

/**
 * An owner-thread reusable direct staging buffer for the {@code byte[]} overloads of
 * {@link RuntimeSurface}. Oversized spikes ({@code > MAX_RETAINED_BYTES}) use a one-shot direct
 * buffer so the retained off-heap scratch stays bounded.
 */
final class DirectScratch {
    /** Largest direct scratch buffer retained across calls. */
    static final int MAX_RETAINED_BYTES = 64 * 1024;

    private ByteBuffer scratch;

    /** {@code bytes} copied into direct memory at {@code [0..length)}; {@code null} for empty. */
    ByteBuffer of(byte[] bytes) {
        if (scratch != null && scratch.capacity() > MAX_RETAINED_BYTES) scratch = null;
        if (bytes == null || bytes.length == 0) return null;
        if (bytes.length > MAX_RETAINED_BYTES) return HybridRuntime.directBuffer(bytes);
        if (scratch == null || scratch.capacity() < bytes.length) {
            int cap = 256;
            while (cap < bytes.length) cap *= 2;
            scratch = ByteBuffer.allocateDirect(cap).order(ByteOrder.LITTLE_ENDIAN);
        }
        ((Buffer) scratch).clear();
        scratch.put(bytes);
        ((Buffer) scratch).flip();
        return scratch;
    }
}
