package io.github.nativeview.host;

import io.github.nativeview.host.generated.NvTables;

import java.nio.Buffer;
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
    /** Wire tag for {@code BoxShape::Path} with {@code ShapeFillRule::NonZero}. */
    public static final int TAG_PATH_NONZERO = 8;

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

    static boolean hasTestBackend() {
        return testBackend != null;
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

    /**
     * Zero-copy direct-buffer variant of {@link #resolveBoxShape}: reads {@code shapeBuf[shapeOffset..shapeOffset+shapeLen)}
     * and writes resolved verbs into direct {@code outVerbs[0..verbCap)} and native-order float
     * coordinates into direct {@code outCoords[0..coordCap*4)} with zero JNI array copies and zero
     * C++ heap allocations (even above 128 verbs or 256 shape bytes).
     */
    public static native int resolveBoxShapeDirect(
            ByteBuffer shapeBuf,
            int shapeOffset,
            int shapeLen,
            float x,
            float y,
            float w,
            float h,
            float insetPx,
            ByteBuffer outVerbs,
            int verbCap,
            ByteBuffer outCoords,
            int coordCap,
            int[] outCounts);

    /** Zero-copy direct-buffer variant of {@link #boxShapeContainsPoint}. */
    public static native boolean boxShapeContainsPointDirect(
            ByteBuffer shapeBuf,
            int shapeOffset,
            int shapeLen,
            float px,
            float py,
            float w,
            float h);

    /** Reusable scratch buffers grown once on demand (zero allocations on steady frames). */
    public static final class Scratch {
        private byte[] verbs;
        private float[] coords;
        private ByteBuffer directVerbs;
        private ByteBuffer directCoords;
        private ByteBuffer directShape;
        private final int[] counts = new int[2];
        private boolean inUse;

        /** Resolves {@code shapeBytes} at logical {@code (x, y, w, h)} with {@code insetPx} into {@code sink}. */
        public boolean resolve(
                byte[] shapeBytes, float x, float y, float w, float h, float insetPx, ClipGeometry.PathSink sink) {
            return resolveTransformed(shapeBytes, x, y, w, h, insetPx, 0f, 0f, 1f, sink);
        }

        /**
         * Zero-copy direct-buffer resolve of {@code shapeBuf} (reads {@code [position, limit)} without
         * mutating position) at logical {@code (x, y, w, h)} with {@code insetPx} into {@code sink}.
         */
        public boolean resolve(
                ByteBuffer shapeBuf, float x, float y, float w, float h, float insetPx, ClipGeometry.PathSink sink) {
            return resolveBufferTransformed(shapeBuf, x, y, w, h, insetPx, 0f, 0f, 1f, sink);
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
                ClipGeometry.PathSink sink) {
            if (!Float.isFinite(density) || !(density > 0f)) return false;
            final float inv = 1f / density;
            return resolveTransformed(
                    shapeBytes, 0f, 0f, wPx * inv, hPx * inv, insetPx * inv, oxPx, oyPx, density, sink);
        }

        /** Zero-copy direct-buffer variant of {@link #resolveScaled(byte[], float, float, float, float, float, float, ClipGeometry.PathSink)}. */
        public boolean resolveScaled(
                ByteBuffer shapeBuf,
                float oxPx,
                float oyPx,
                float wPx,
                float hPx,
                float insetPx,
                float density,
                ClipGeometry.PathSink sink) {
            if (!Float.isFinite(density) || !(density > 0f)) return false;
            final float inv = 1f / density;
            return resolveBufferTransformed(
                    shapeBuf, 0f, 0f, wPx * inv, hPx * inv, insetPx * inv, oxPx, oyPx, density, sink);
        }

        private ByteBuffer stageShapeBytes(byte[] shapeBytes) {
            if (directShape == null || directShape.capacity() < shapeBytes.length) {
                final int cap = grownCapacity(directShape == null ? 256 : directShape.capacity(),
                        shapeBytes.length, 65536 * 4);
                directShape = ByteBuffer.allocateDirect(cap).order(ByteOrder.LITTLE_ENDIAN);
            }
            ((Buffer) directShape).clear();
            directShape.put(shapeBytes);
            ((Buffer) directShape).flip();
            return directShape;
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
                ClipGeometry.PathSink sink) {
            if (shapeBytes == null || shapeBytes.length < 4 || sink == null) return false;
            if (inUse) {
                return new Scratch().resolveTransformed(shapeBytes, x, y, w, h, insetPx, tx, ty, scale, sink);
            }
            inUse = true;
            try {
                final Backend b = testBackend;
                if (b != null) {
                    return resolveWithBackend(b, shapeBytes, x, y, w, h, insetPx, tx, ty, scale, sink);
                }
                if (shapeBytes.length > 65536 * 4) return false;
                final ByteBuffer staged = stageShapeBytes(shapeBytes);
                return resolveDirect(staged, 0, shapeBytes.length, x, y, w, h, insetPx, tx, ty, scale, sink);
            } finally {
                inUse = false;
            }
        }

        private boolean resolveBufferTransformed(
                ByteBuffer shapeBuf,
                float x,
                float y,
                float w,
                float h,
                float insetPx,
                float tx,
                float ty,
                float scale,
                ClipGeometry.PathSink sink) {
            if (shapeBuf == null || sink == null) return false;
            final int pos = ((Buffer) shapeBuf).position();
            final int len = ((Buffer) shapeBuf).limit() - pos;
            if (len < 4) return false;
            if (inUse) {
                return new Scratch().resolveBufferTransformed(shapeBuf, x, y, w, h, insetPx, tx, ty, scale, sink);
            }
            inUse = true;
            try {
                final Backend b = testBackend;
                if (b != null) {
                    final byte[] tmp = copySlice(shapeBuf, pos, len);
                    return resolveWithBackend(b, tmp, x, y, w, h, insetPx, tx, ty, scale, sink);
                }
                if (shapeBuf.isDirect()) {
                    return resolveDirect(shapeBuf, pos, len, x, y, w, h, insetPx, tx, ty, scale, sink);
                }
                if (len > 65536 * 4) return false;
                if (directShape == null || directShape.capacity() < len) {
                    final int cap = grownCapacity(directShape == null ? 256 : directShape.capacity(), len, 65536 * 4);
                    directShape = ByteBuffer.allocateDirect(cap).order(ByteOrder.LITTLE_ENDIAN);
                }
                ((Buffer) directShape).clear();
                if (shapeBuf.hasArray()) {
                    directShape.put(shapeBuf.array(), shapeBuf.arrayOffset() + pos, len);
                } else {
                    final ByteBuffer dup = shapeBuf.duplicate();
                    ((Buffer) dup).position(pos);
                    ((Buffer) dup).limit(pos + len);
                    directShape.put(dup);
                }
                ((Buffer) directShape).flip();
                return resolveDirect(directShape, 0, len, x, y, w, h, insetPx, tx, ty, scale, sink);
            } finally {
                inUse = false;
            }
        }

        private boolean resolveDirect(
                ByteBuffer shapeBuf,
                int shapeOffset,
                int shapeLen,
                float x,
                float y,
                float w,
                float h,
                float insetPx,
                float tx,
                float ty,
                float scale,
                ClipGeometry.PathSink sink) {
            if (directVerbs == null) directVerbs = ByteBuffer.allocateDirect(INITIAL_VERBS);
            if (directCoords == null) {
                directCoords = ByteBuffer.allocateDirect(INITIAL_COORDS * 4).order(ByteOrder.nativeOrder());
            }
            int vCap = directVerbs.capacity();
            int cCap = directCoords.capacity() >>> 2;
            int status = resolveBoxShapeDirect(
                    shapeBuf, shapeOffset, shapeLen, x, y, w, h, insetPx,
                    directVerbs, vCap, directCoords, cCap, counts);
            if (status == STATUS_TRUNCATED) {
                final int needV = counts[0];
                final int needC = counts[1];
                if (needV < 0 || needC < 0 || needV > MAX_OUT_VERBS || needC > MAX_OUT_COORDS) {
                    return false;
                }
                if (needV > vCap) {
                    vCap = grownCapacity(vCap, needV, MAX_OUT_VERBS);
                    directVerbs = ByteBuffer.allocateDirect(vCap);
                }
                if (needC > cCap) {
                    cCap = grownCapacity(cCap, needC, MAX_OUT_COORDS);
                    directCoords = ByteBuffer.allocateDirect(cCap * 4).order(ByteOrder.nativeOrder());
                }
                status = resolveBoxShapeDirect(
                        shapeBuf, shapeOffset, shapeLen, x, y, w, h, insetPx,
                        directVerbs, vCap, directCoords, cCap, counts);
            }
            if (status != STATUS_OK) return false;
            final int vCount = counts[0];
            final int cCount = counts[1];
            if (vCount <= 0 || vCount > vCap || cCount < 0 || cCount > cCap) return false;
            int ci = 0;
            final boolean identity = tx == 0f && ty == 0f && scale == 1f;
            for (int vi = 0; vi < vCount; vi++) {
                switch (directVerbs.get(vi)) {
                    case VERB_MOVE_TO:
                        if (ci + 2 > cCount) return false;
                        if (identity) {
                            sink.moveTo(directCoords.getFloat(ci << 2), directCoords.getFloat((ci + 1) << 2));
                        } else {
                            sink.moveTo(
                                    tx + directCoords.getFloat(ci << 2) * scale,
                                    ty + directCoords.getFloat((ci + 1) << 2) * scale);
                        }
                        ci += 2;
                        break;
                    case VERB_LINE_TO:
                        if (ci + 2 > cCount) return false;
                        if (identity) {
                            sink.lineTo(directCoords.getFloat(ci << 2), directCoords.getFloat((ci + 1) << 2));
                        } else {
                            sink.lineTo(
                                    tx + directCoords.getFloat(ci << 2) * scale,
                                    ty + directCoords.getFloat((ci + 1) << 2) * scale);
                        }
                        ci += 2;
                        break;
                    case VERB_CUBIC_TO:
                        if (ci + 6 > cCount) return false;
                        if (identity) {
                            sink.cubicTo(
                                    directCoords.getFloat(ci << 2), directCoords.getFloat((ci + 1) << 2),
                                    directCoords.getFloat((ci + 2) << 2), directCoords.getFloat((ci + 3) << 2),
                                    directCoords.getFloat((ci + 4) << 2), directCoords.getFloat((ci + 5) << 2));
                        } else {
                            sink.cubicTo(
                                    tx + directCoords.getFloat(ci << 2) * scale,
                                    ty + directCoords.getFloat((ci + 1) << 2) * scale,
                                    tx + directCoords.getFloat((ci + 2) << 2) * scale,
                                    ty + directCoords.getFloat((ci + 3) << 2) * scale,
                                    tx + directCoords.getFloat((ci + 4) << 2) * scale,
                                    ty + directCoords.getFloat((ci + 5) << 2) * scale);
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

        private boolean resolveWithBackend(
                Backend b,
                byte[] shapeBytes,
                float x,
                float y,
                float w,
                float h,
                float insetPx,
                float tx,
                float ty,
                float scale,
                ClipGeometry.PathSink sink) {
            if (verbs == null) verbs = new byte[INITIAL_VERBS];
            if (coords == null) coords = new float[INITIAL_COORDS];
            int status = b.resolveBoxShape(shapeBytes, x, y, w, h, insetPx, verbs, coords, counts);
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
                status = b.resolveBoxShape(shapeBytes, x, y, w, h, insetPx, verbs, coords, counts);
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
            byte[] shapeBytes, float x, float y, float w, float h, float insetPx, ClipGeometry.PathSink sink) {
        return THREAD_SCRATCH.get().resolve(shapeBytes, x, y, w, h, insetPx, sink);
    }

    /** Zero-copy direct-buffer variant of {@link #resolve(byte[], float, float, float, float, float, ClipGeometry.PathSink)}. */
    public static boolean resolve(
            ByteBuffer shapeBuf, float x, float y, float w, float h, float insetPx, ClipGeometry.PathSink sink) {
        return THREAD_SCRATCH.get().resolve(shapeBuf, x, y, w, h, insetPx, sink);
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
            ClipGeometry.PathSink sink) {
        return THREAD_SCRATCH.get().resolveScaled(shapeBytes, oxPx, oyPx, wPx, hPx, insetPx, density, sink);
    }

    /** Zero-copy direct-buffer variant of {@link #resolveScaled(byte[], float, float, float, float, float, float, ClipGeometry.PathSink)}. */
    public static boolean resolveScaled(
            ByteBuffer shapeBuf,
            float oxPx,
            float oyPx,
            float wPx,
            float hPx,
            float insetPx,
            float density,
            ClipGeometry.PathSink sink) {
        return THREAD_SCRATCH.get().resolveScaled(shapeBuf, oxPx, oyPx, wPx, hPx, insetPx, density, sink);
    }

    /** Point-in-shape hit-test in logical coordinates. */
    public static boolean containsPoint(byte[] shapeBytes, float px, float py, float w, float h) {
        if (shapeBytes == null || shapeBytes.length < 4) return false;
        final Backend b = testBackend;
        return b != null
                ? b.boxShapeContainsPoint(shapeBytes, px, py, w, h)
                : boxShapeContainsPoint(shapeBytes, px, py, w, h);
    }

    /** Zero-copy direct-buffer point-in-shape hit-test in logical coordinates. */
    public static boolean containsPoint(ByteBuffer shapeBuf, float px, float py, float w, float h) {
        if (shapeBuf == null) return false;
        final int pos = ((Buffer) shapeBuf).position();
        final int len = ((Buffer) shapeBuf).limit() - pos;
        if (len < 4) return false;
        final Backend b = testBackend;
        if (b != null) return b.boxShapeContainsPoint(copySlice(shapeBuf, pos, len), px, py, w, h);
        return shapeBuf.isDirect()
                ? boxShapeContainsPointDirect(shapeBuf, pos, len, px, py, w, h)
                : boxShapeContainsPoint(copySlice(shapeBuf, pos, len), px, py, w, h);
    }

    /** Point-in-shape hit-test for physical-pixel coordinates and box dimensions at {@code density}. */
    public static boolean containsPointScaled(
            byte[] shapeBytes, float pxPx, float pyPx, float wPx, float hPx, float density) {
        if (!Float.isFinite(density) || !(density > 0f)) return false;
        final float inv = 1f / density;
        return containsPoint(shapeBytes, pxPx * inv, pyPx * inv, wPx * inv, hPx * inv);
    }

    /** Zero-copy direct-buffer point-in-shape hit-test for physical-pixel coordinates at {@code density}. */
    public static boolean containsPointScaled(
            ByteBuffer shapeBuf, float pxPx, float pyPx, float wPx, float hPx, float density) {
        if (!Float.isFinite(density) || !(density > 0f)) return false;
        final float inv = 1f / density;
        return containsPoint(shapeBuf, pxPx * inv, pyPx * inv, wPx * inv, hPx * inv);
    }

    private static byte[] copySlice(ByteBuffer buf, int pos, int len) {
        final byte[] out = new byte[len];
        if (buf.hasArray()) {
            System.arraycopy(buf.array(), buf.arrayOffset() + pos, out, 0, len);
        } else {
            final int prevPos = ((Buffer) buf).position();
            ((Buffer) buf).position(pos);
            try {
                buf.get(out, 0, len);
            } finally {
                ((Buffer) buf).position(prevPos);
            }
        }
        return out;
    }

    /**
     * Returns {@code true} when {@code shapeBytes} encodes a {@code BoxShape::Path} with the
     * {@code NonZero} winding fill rule ({@link #TAG_PATH_NONZERO}).
     */
    public static boolean isNonZeroFillRule(byte[] shapeBytes) {
        if (shapeBytes == null || shapeBytes.length < 4 || (shapeBytes.length & 3) != 0) return false;
        final int tag = (shapeBytes[0] & 0xFF)
                | ((shapeBytes[1] & 0xFF) << 8)
                | ((shapeBytes[2] & 0xFF) << 16)
                | ((shapeBytes[3] & 0xFF) << 24);
        return tag == TAG_PATH_NONZERO;
    }

    /** Zero-copy {@link ByteBuffer} variant of {@link #isNonZeroFillRule(byte[])}. */
    public static boolean isNonZeroFillRule(ByteBuffer shapeBuf) {
        if (shapeBuf == null) return false;
        final int pos = ((Buffer) shapeBuf).position();
        final int rem = ((Buffer) shapeBuf).limit() - pos;
        if (rem < 4 || (rem & 3) != 0) return false;
        final int tag = (shapeBuf.get(pos) & 0xFF)
                | ((shapeBuf.get(pos + 1) & 0xFF) << 8)
                | ((shapeBuf.get(pos + 2) & 0xFF) << 16)
                | ((shapeBuf.get(pos + 3) & 0xFF) << 24);
        return tag == TAG_PATH_NONZERO;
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
}
