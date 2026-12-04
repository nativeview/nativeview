package io.github.nativeview.host;

import java.nio.ByteBuffer;
import java.nio.ByteOrder;

/** One size-checked {@code u32} slab with its count (dirty / moved / removed / resource ids). */
final class IdSlab {
    private ByteBuffer buf;
    private int base;
    private int count;

    void bind(ByteBuffer b, int n) {
        buf = b == null ? null : b.order(ByteOrder.LITTLE_ENDIAN);
        base = b == null ? 0 : b.position();
        count = n;
    }

    int count() {
        return count;
    }

    /** {@code id} is in this slab, whose ids were checked strictly ascending on attach (O(log n)). */
    boolean containsAscending(int id) {
        return FrameSlabs.indexOfAscending(buf, base, 4, count, id) >= 0;
    }

    int get(int i, String what) {
        if (i < 0 || i >= count) throw new IndexOutOfBoundsException(what + " " + i + " of " + count);
        return buf.getInt(base + i * 4);
    }
}
