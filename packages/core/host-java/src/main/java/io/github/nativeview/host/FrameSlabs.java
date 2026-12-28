package io.github.nativeview.host;

import io.github.nativeview.host.generated.NvRuntimeAbi;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;

/**
 * Little-endian views over the frame's direct slab buffers and the ingress checks every slab
 * passes once on {@link SceneReader#attach}, so later reads are O(1) bounds checks.
 */
final class FrameSlabs {
    private FrameSlabs() {}

    static int count(long v, String what) {
        if (v < 0 || v > Integer.MAX_VALUE) throw new SceneException(SceneException.Kind.MISSING_SLAB, what + " " + v);
        return (int) v;
    }

    static int idSlab(ByteBuffer b, long n, String what) {
        final int c = count(n, what);
        requireBytes(b, (long) c * 4, what);
        return c;
    }

    static void requireNodeIndexes(ByteBuffer b, int n, int cap, String what) {
        final ByteBuffer d = le(b);
        final int at = base(b);
        for (int i = 0; i < n; i++) {
            final int idx = d.getInt(at + i * 4);
            if (idx <= 0 || idx >= cap) {
                throw new SceneException(SceneException.Kind.INVALID_NODE, what + " index " + Integer.toUnsignedString(idx));
            }
        }
    }

    /** Unsigned {@code u32}s at {@code offset} of each {@code stride}-byte record are strictly ascending. */
    static void requireAscending(ByteBuffer b, int offset, int stride, int n, String what) {
        final ByteBuffer d = le(b);
        final int at = base(b) + offset;
        for (int i = 1; i < n; i++) {
            if (Integer.compareUnsigned(d.getInt(at + (i - 1) * stride), d.getInt(at + i * stride)) >= 0) {
                throw new SceneException(SceneException.Kind.INVALID_NODE, what + " are not strictly ascending at " + i);
            }
        }
    }

    static void requireBytes(ByteBuffer buf, long count, String what) {
        if (count < 0) throw new SceneException(SceneException.Kind.MISSING_SLAB, what + " count " + count);
        if (count == 0) return;
        if (buf == null || buf.remaining() < count) {
            throw new SceneException(SceneException.Kind.MISSING_SLAB,
                    what + " holds " + (buf == null ? "null" : buf.remaining()) + " bytes, need " + count);
        }
    }

    static ByteBuffer le(ByteBuffer b) {
        return b == null ? null : b.order(ByteOrder.LITTLE_ENDIAN);
    }

    static int base(ByteBuffer b) {
        return b == null ? 0 : b.position();
    }

    /**
     * Index of {@code key} among {@code count} strictly ascending (unsigned) {@code u32}s at
     * {@code base + i * stride} of {@code d}, or {@code -1} (O(log count)); the order was checked
     * on attach ({@link #requireAscending}).
     */
    static int indexOfAscending(ByteBuffer d, int base, int stride, int count, int key) {
        int lo = 0;
        int hi = count - 1;
        while (lo <= hi) {
            final int mid = (lo + hi) >>> 1;
            final int c = Integer.compareUnsigned(d.getInt(base + mid * stride), key);
            if (c == 0) return mid;
            if (c < 0) {
                lo = mid + 1;
            } else {
                hi = mid - 1;
            }
        }
        return -1;
    }

    /** Validates {@code NvParamOverride} slab size, kind bounds, and strictly ascending {@code (node_id, key)}. */
    static void requireParamOverrides(ByteBuffer b, int n) {
        final int stride = NvRuntimeAbi.SIZEOF_PARAM_OVERRIDE;
        requireBytes(b, (long) n * stride, "paramOverrides");
        if (n == 0) return;
        final ByteBuffer d = le(b);
        final int at = base(b);
        int prevNode = 0;
        long prevKey = 0L;
        for (int i = 0; i < n; i++) {
            final int off = at + i * stride;
            final int kind = d.getInt(off + NvRuntimeAbi.PARAM_OVERRIDE_OFFSET_KIND);
            if (Integer.compareUnsigned(kind, NvRuntimeAbi.PARAM_OVERRIDE_KIND_MAX) > 0) {
                throw new SceneException(SceneException.Kind.INVALID_NODE, "param override kind " + kind);
            }
            final int node = d.getInt(off + NvRuntimeAbi.PARAM_OVERRIDE_OFFSET_NODE_ID);
            final long key = d.getLong(off + NvRuntimeAbi.PARAM_OVERRIDE_OFFSET_KEY);
            if (i > 0) {
                final int nc = Integer.compareUnsigned(prevNode, node);
                if (nc > 0 || (nc == 0 && Long.compareUnsigned(prevKey, key) >= 0)) {
                    throw new SceneException(SceneException.Kind.INVALID_NODE, "param overrides not strictly ascending at " + i);
                }
            }
            prevNode = node;
            prevKey = key;
        }
    }

    /** O(log count) packed {@code (start << 32) | end} range of {@code nodeId} in {@code paramOverrides}. */
    static long paramOverridesRange(ByteBuffer d, int base, int count, int nodeId) {
        if (count == 0) return 0L;
        final int stride = NvRuntimeAbi.SIZEOF_PARAM_OVERRIDE;
        final int nodeOff = base + NvRuntimeAbi.PARAM_OVERRIDE_OFFSET_NODE_ID;
        int lo = 0, hi = count;
        while (lo < hi) {
            final int mid = (lo + hi) >>> 1;
            if (Integer.compareUnsigned(d.getInt(nodeOff + mid * stride), nodeId) < 0) lo = mid + 1;
            else hi = mid;
        }
        final int start = lo;
        hi = count;
        while (lo < hi) {
            final int mid = (lo + hi) >>> 1;
            if (Integer.compareUnsigned(d.getInt(nodeOff + mid * stride), nodeId) <= 0) lo = mid + 1;
            else hi = mid;
        }
        return start < lo ? (((long) start << 32) | (lo & 0xFFFFFFFFL)) : 0L;
    }
}
