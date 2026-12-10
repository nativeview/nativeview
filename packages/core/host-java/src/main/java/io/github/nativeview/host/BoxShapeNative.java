package io.github.nativeview.host;

import io.github.nativeview.host.generated.NvTables;

import java.nio.ByteBuffer;
import java.nio.ByteOrder;

/**
 * Single-source JNI bridge to {@code libnv_runtime}'s {@code nv_box_shape_resolve} and
 * {@code nv_box_shape_contains_point} C ABI for flat {@code nv.res.box_shape} resources.
 *
 * <p>Never duplicates polygon filleting, superellipse math, or curved ray-casting in Java/Kotlin:
 * all geometry is resolved by the Rust kernel and streamed into caller-owned or per-thread scratch
 * buffers with zero steady-state allocations.
 */
public final class BoxShapeNative {
    private BoxShapeNative() {}

    /** Canonical resource kind key ({@code nv.res.box_shape}) from generated table metadata. */
    public static final Key64 RESOURCE_KIND = NvTables.Visual.BORDER_SHAPE_RESOURCE_KIND;

    /** {@code NV_PATH_VERB_MOVE_TO}: 2 floats {@code (x, y)}. */
    public static final byte VERB_MOVE_TO = 0;
    /** {@code NV_PATH_VERB_LINE_TO}: 2 floats {@code (x, y)}. */
    public static final byte VERB_LINE_TO = 1;
    /** {@code NV_PATH_VERB_CUBIC_TO}: 6 floats {@code (c1x, c1y, c2x, c2y, x, y)}. */
    public static final byte VERB_CUBIC_TO = 2;
    /** {@code NV_PATH_VERB_CLOSE}: 0 floats. */
    public static final byte VERB_CLOSE = 3;

    /** {@code nv_box_shape_resolve} status: invalid input or empty dimensions. */
    public static final int STATUS_INVALID = 0;
    /** {@code nv_box_shape_resolve} status: resolved completely into caller buffers. */
    public static final int STATUS_OK = 1;
    /** {@code nv_box_shape_resolve} status: truncated; {@code outCounts} holds required sizes. */
    public static final int STATUS_TRUNCATED = 2;

    private static final int INITIAL_VERBS = 128;
    private static final int INITIAL_COORDS = 512;
    /** Upper bound on resolved verbs; larger truncation requests are rejected, never allocated. */
    public static final int MAX_OUT_VERBS = 1 << 20;
    /** Upper bound on resolved coordinates; mirrors {@code kMaxOutCoords} in {@code jni/BoxShape.cpp}. */
    public static final int MAX_OUT_COORDS = 1 << 22;

    /** Zero-allocation callback sink for resolved cubic Bézier path verbs. */
    public interface PathSink extends ClipGeometry.PathSink {
        @Override void moveTo(float x, float y);
        @Override void lineTo(float x, float y);
        @Override void cubicTo(float c1x, float c1y, float c2x, float c2y, float x, float y);
        @Override void close();
    }

    /** Optional test-only backend hook so pure-JVM / Robolectric tests can run without JNI libs. */
    public interface Backend {
        int resolveBoxShape(
                byte[] shapeBytes, float x, float y, float w, float h, float insetPx,
                byte[] outVerbs, float[] outCoords, int[] outCounts);

        boolean boxShapeContainsPoint(byte[] shapeBytes, float px, float py, float w, float h);
    }

    private static volatile Backend testBackend;

    /** Installs a test backend ({@code null} restores direct JNI calls to {@code libnv_runtime}). */
    public static void setTestBackend(Backend backend) {
        testBackend = backend;
    }

    /**
     * Resolves flat {@code nv.res.box_shape} bytes via {@code nv_box_shape_resolve}.
     * Writes {@code [verbCount, coordCount]} into {@code outCounts[0..2)} and returns
     * {@link #STATUS_OK}, {@link #STATUS_TRUNCATED}, or {@link #STATUS_INVALID}.
     */
    public static native int resolveBoxShape(
            byte[] shapeBytes,
            float x,
            float y,
            float w,
            float h,
            float insetPx,
            byte[] outVerbs,
            float[] outCoords,
            int[] outCounts);

    /**
     * Evaluates whether local point {@code (px, py)} inside {@code (0..w, 0..h)} lies within flat
     * {@code nv.res.box_shape} bytes via {@code nv_box_shape_contains_point}.
     */
    public static native boolean boxShapeContainsPoint(
            byte[] shapeBytes,
            float px,
            float py,
            float w,
            float h);

    /** Reusable scratch buffers grown once on demand (zero allocations on steady frames). */
    public static final class Scratch {
        private byte[] verbs = new byte[INITIAL_VERBS];
        private float[] coords = new float[INITIAL_COORDS];
        private final int[] counts = new int[2];

        /** Resolves {@code shapeBytes} at logical {@code (x, y, w, h)} with {@code insetPx} into {@code sink}. */
        public boolean resolve(
                byte[] shapeBytes, float x, float y, float w, float h, float insetPx, PathSink sink) {
            return resolveTransformed(shapeBytes, x, y, w, h, insetPx, 0f, 0f, 1f, sink);
        }

        /**
         * Resolves {@code shapeBytes} for a physical-pixel rect {@code (oxPx, oyPx, wPx, hPx)} with
         * physical {@code insetPx} and {@code density}, resolving in logical dp and scaling emitted
         * coordinates by {@code density} around {@code (oxPx, oyPx)}.
         */
        public boolean resolveScaled(
                byte[] shapeBytes,
                float oxPx,
                float oyPx,
                float wPx,
                float hPx,
                float insetPx,
                float density,
                PathSink sink) {
            if (!Float.isFinite(density) || !(density > 0f)) return false;
            final float inv = 1f / density;
            return resolveTransformed(
                    shapeBytes, 0f, 0f, wPx * inv, hPx * inv, insetPx * inv, oxPx, oyPx, density, sink);
        }

        private boolean resolveTransformed(
                byte[] shapeBytes,
                float x,
                float y,
                float w,
                float h,
                float insetPx,
                float tx,
                float ty,
                float scale,
                PathSink sink) {
            if (shapeBytes == null || shapeBytes.length < 4 || sink == null) return false;
            int status = invokeResolve(shapeBytes, x, y, w, h, insetPx, verbs, coords, counts);
            if (status == STATUS_TRUNCATED) {
                final int needV = counts[0];
                final int needC = counts[1];
                if (needV < 0 || needC < 0 || needV > MAX_OUT_VERBS || needC > MAX_OUT_COORDS) {
                    return false;
                }
                if (needV > verbs.length) verbs = new byte[grownCapacity(verbs.length, needV, MAX_OUT_VERBS)];
                if (needC > coords.length) {
                    coords = new float[grownCapacity(coords.length, needC, MAX_OUT_COORDS)];
                }
                status = invokeResolve(shapeBytes, x, y, w, h, insetPx, verbs, coords, counts);
            }
            if (status != STATUS_OK) return false;
            final int vCount = counts[0];
            final int cCount = counts[1];
            if (vCount <= 0 || vCount > verbs.length || cCount < 0 || cCount > coords.length) return false;
            int ci = 0;
            final boolean identity = tx == 0f && ty == 0f && scale == 1f;
            for (int vi = 0; vi < vCount; vi++) {
                switch (verbs[vi]) {
                    case VERB_MOVE_TO:
                        if (ci + 2 > cCount) return false;
                        if (identity) sink.moveTo(coords[ci], coords[ci + 1]);
                        else sink.moveTo(tx + coords[ci] * scale, ty + coords[ci + 1] * scale);
                        ci += 2;
                        break;
                    case VERB_LINE_TO:
                        if (ci + 2 > cCount) return false;
                        if (identity) sink.lineTo(coords[ci], coords[ci + 1]);
                        else sink.lineTo(tx + coords[ci] * scale, ty + coords[ci + 1] * scale);
                        ci += 2;
                        break;
                    case VERB_CUBIC_TO:
                        if (ci + 6 > cCount) return false;
                        if (identity) {
                            sink.cubicTo(
                                    coords[ci], coords[ci + 1],
                                    coords[ci + 2], coords[ci + 3],
                                    coords[ci + 4], coords[ci + 5]);
                        } else {
                            sink.cubicTo(
                                    tx + coords[ci] * scale, ty + coords[ci + 1] * scale,
                                    tx + coords[ci + 2] * scale, ty + coords[ci + 3] * scale,
                                    tx + coords[ci + 4] * scale, ty + coords[ci + 5] * scale);
                        }
                        ci += 6;
                        break;
                    case VERB_CLOSE:
                        sink.close();
                        break;
                    default:
                        return false;
                }
            }
            return true;
        }
    }

    /** Doubles {@code current} (without {@code int} overflow) up to {@code cap}, at least {@code need}. */
    static int grownCapacity(int current, int need, int cap) {
        return (int) Math.min((long) cap, Math.max((long) need, (long) current * 2L));
    }

    private static final ThreadLocal<Scratch> THREAD_SCRATCH = ThreadLocal.withInitial(Scratch::new);

    /**
     * Resolves {@code shapeBytes} using per-thread reusable scratch buffers (grows once, zero
     * steady-state allocations) and streams verbs into {@code sink}.
     */
    public static boolean resolve(
            byte[] shapeBytes, float x, float y, float w, float h, float insetPx, PathSink sink) {
        return THREAD_SCRATCH.get().resolve(shapeBytes, x, y, w, h, insetPx, sink);
    }

    /**
     * Resolves {@code shapeBytes} for a physical-pixel rect {@code (oxPx, oyPx, wPx, hPx)} with
     * physical {@code insetPx} and {@code density} using per-thread reusable scratch buffers.
     */
    public static boolean resolveScaled(
            byte[] shapeBytes,
            float oxPx,
            float oyPx,
            float wPx,
            float hPx,
            float insetPx,
            float density,
            PathSink sink) {
        return THREAD_SCRATCH.get().resolveScaled(shapeBytes, oxPx, oyPx, wPx, hPx, insetPx, density, sink);
    }

    /** Point-in-shape hit-test in logical coordinates. */
    public static boolean containsPoint(byte[] shapeBytes, float px, float py, float w, float h) {
        if (shapeBytes == null || shapeBytes.length < 4) return false;
        final Backend b = testBackend;
        return b != null
                ? b.boxShapeContainsPoint(shapeBytes, px, py, w, h)
                : boxShapeContainsPoint(shapeBytes, px, py, w, h);
    }

    /** Point-in-shape hit-test for physical-pixel coordinates and box dimensions at {@code density}. */
    public static boolean containsPointScaled(
            byte[] shapeBytes, float pxPx, float pyPx, float wPx, float hPx, float density) {
        if (!Float.isFinite(density) || !(density > 0f)) return false;
        final float inv = 1f / density;
        return containsPoint(shapeBytes, pxPx * inv, pyPx * inv, wPx * inv, hPx * inv);
    }

    /**
     * Copies active {@code nv.res.box_shape} bytes out of a scene resource buffer, returning
     * {@code null} when null, misaligned, empty, or {@code BoxShape::None} (tag {@code 0}).
     */
    public static byte[] copyActiveBytes(ByteBuffer raw) {
        if (raw == null) return null;
        final ByteBuffer dup = raw.duplicate().order(ByteOrder.LITTLE_ENDIAN);
        final int rem = dup.remaining();
        if (rem < 4 || (rem & 3) != 0) return null;
        final int tag = dup.getInt(dup.position());
        if (tag == 0) return null;
        final byte[] copy = new byte[rem];
        dup.get(copy);
        return copy;
    }

    private static int invokeResolve(
            byte[] shapeBytes, float x, float y, float w, float h, float insetPx,
            byte[] outVerbs, float[] outCoords, int[] outCounts) {
        final Backend b = testBackend;
        return b != null
                ? b.resolveBoxShape(shapeBytes, x, y, w, h, insetPx, outVerbs, outCoords, outCounts)
                : resolveBoxShape(shapeBytes, x, y, w, h, insetPx, outVerbs, outCoords, outCounts);
    }
}
