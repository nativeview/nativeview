package io.github.nativeview.host;

import java.nio.Buffer;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;

/**
 * Single-source G2 continuous corner bridge ({@code border-curve: continuous} routed through
 * {@link BoxShapeNative} / {@code nv_box_shape_resolve}) and scroll {@code fadingEdgeLength} stop
 * math. Falls back to circular corners when native JNI is not loaded (pure-JVM / Robolectric).
 */
public final class ClipGeometry {
    private ClipGeometry() {}

    /** Maximum lead-in extension factor ({@code p / r}) of Apple {@code kCACornerCurveContinuous}. */
    public static final float CONTINUOUS_EXTENSION = 1.528665f;

    /** Fixed byte length of a flat {@code nv.res.box_shape} {@code BoxShape::Rect} payload. */
    public static final int CONTINUOUS_RRECT_BYTES = 68;

    private static final int TAG_RECT = 1;
    private static final int CORNER_KIND_SQUIRCLE = 1;
    private static final float KAPPA_90 = 0.5522848f;

    /** Cached after the first {@link UnsatisfiedLinkError} so pure-JVM fallback has zero throw cost. */
    private static volatile boolean nativeUnavailable;

    private static final ThreadLocal<ByteBuffer> CONTINUOUS_SHAPE_BUF = ThreadLocal.withInitial(() -> {
        final ByteBuffer buf = ByteBuffer.allocateDirect(CONTINUOUS_RRECT_BYTES).order(ByteOrder.LITTLE_ENDIAN);
        buf.putInt(0, TAG_RECT);
        for (int i = 0; i < 4; i++) {
            final int base = (1 + i * 4) * 4;
            buf.putFloat(base, 0f);
            buf.putFloat(base + 4, 0f);
            buf.putInt(base + 8, CORNER_KIND_SQUIRCLE);
            buf.putFloat(base + 12, 0f);
        }
        return buf;
    });

    /** Zero-allocation callback sink for {@link #emitContinuousRRect}. */
    public interface PathSink {
        void moveTo(float x, float y);
        void lineTo(float x, float y);
        void cubicTo(float c1x, float c1y, float c2x, float c2y, float x, float y);
        void close();
    }

    /** Single-axis scroll fading-edge extents and 4-stop alpha mask math. */
    public static final class FadingEdge {
        private FadingEdge() {}

        public static void computeExtents(
                float scrollOffset, float contentExtent, float viewportExtent, float fadingEdgeLength, float[] outStartEnd) {
            outStartEnd[0] = 0f;
            outStartEnd[1] = 0f;
            if (!Float.isFinite(scrollOffset) || !Float.isFinite(contentExtent) || !Float.isFinite(viewportExtent)
                    || !Float.isFinite(fadingEdgeLength) || viewportExtent <= 0f || fadingEdgeLength <= 0f) return;
            final float maxScroll = contentExtent - viewportExtent;
            if (maxScroll <= 0.5f) return;
            final float clamped = Math.max(0f, Math.min(scrollOffset, maxScroll));
            final float cap = Math.min(fadingEdgeLength, viewportExtent * 0.5f);
            outStartEnd[0] = Math.min(clamped, cap);
            outStartEnd[1] = Math.min(maxScroll - clamped, cap);
        }

        public static boolean maskStops(float startPx, float endPx, float viewportExtent, float[] pos4, float[] alpha4) {
            if (!Float.isFinite(viewportExtent) || viewportExtent <= 0f) return false;
            final float s = Float.isFinite(startPx) && startPx > 0f ? Math.min(0.5f, Math.max(0f, startPx / viewportExtent)) : 0f;
            final float e = Float.isFinite(endPx) && endPx > 0f ? Math.min(0.5f, Math.max(0f, endPx / viewportExtent)) : 0f;
            if (s <= 0f && e <= 0f) return false;
            pos4[0] = 0f; pos4[1] = s; pos4[2] = 1f - e; pos4[3] = 1f;
            alpha4[0] = s > 0f ? 0f : 1f; alpha4[1] = 1f; alpha4[2] = 1f; alpha4[3] = e > 0f ? 0f : 1f;
            return true;
        }

        /** Single-axis scroll fading stops written into caller-owned 4-element buffers (zero allocation). */
        public static boolean resolveAxisStops(
                float scrollOffset, float contentExtent, float viewportExtent, float fadingEdgeLength,
                float[] pos4, float[] alpha4) {
            if (!Float.isFinite(scrollOffset) || !Float.isFinite(contentExtent) || !Float.isFinite(viewportExtent)
                    || !Float.isFinite(fadingEdgeLength) || viewportExtent <= 0f || fadingEdgeLength <= 0f) return false;
            final float maxScroll = contentExtent - viewportExtent;
            if (maxScroll <= 0.5f) return false;
            final float clamped = Math.max(0f, Math.min(scrollOffset, maxScroll));
            final float cap = Math.min(fadingEdgeLength, viewportExtent * 0.5f);
            return maskStops(Math.min(clamped, cap), Math.min(maxScroll - clamped, cap), viewportExtent, pos4, alpha4);
        }
    }

    /**
     * Encodes a flat {@code nv.res.box_shape} {@code BoxShape::Rect} with four uniform
     * {@code CornerKind::Squircle} corners of logical {@code radius} into {@code dst[0..68)}
     * (little-endian, zero allocations).
     */
    public static void encodeContinuousRRect(float radius, ByteBuffer dst) {
        final float r = (Float.isFinite(radius) && radius > 0f) ? radius : 0f;
        dst.order(ByteOrder.LITTLE_ENDIAN);
        dst.putInt(0, TAG_RECT);
        for (int i = 0; i < 4; i++) {
            final int base = (1 + i * 4) * 4;
            dst.putFloat(base, 0f);
            dst.putFloat(base + 4, r);
            dst.putInt(base + 8, CORNER_KIND_SQUIRCLE);
            dst.putFloat(base + 12, 0f);
        }
        ((Buffer) dst).position(0);
        ((Buffer) dst).limit(CONTINUOUS_RRECT_BYTES);
    }

    private static float clampRadius(float w, float h, float radius) {
        if (Float.isNaN(radius) || radius <= 0f) return 0f;
        return Math.min(radius, Math.min(w * 0.5f, h * 0.5f));
    }

    private static ByteBuffer threadContinuousBuffer(float radius) {
        final float r = (Float.isFinite(radius) && radius > 0f) ? radius : 0f;
        final ByteBuffer buf = CONTINUOUS_SHAPE_BUF.get();
        buf.putFloat(8, r);
        buf.putFloat(24, r);
        buf.putFloat(40, r);
        buf.putFloat(56, r);
        ((Buffer) buf).position(0);
        ((Buffer) buf).limit(CONTINUOUS_RRECT_BYTES);
        return buf;
    }

    private static void emitCircularRRect(float x, float y, float w, float h, float r, PathSink sink) {
        final float k = r * KAPPA_90;
        final float l = x, t = y, ri = x + w, b = y + h;
        sink.moveTo(l + r, t);
        sink.lineTo(ri - r, t);
        sink.cubicTo(ri - r + k, t, ri, t + r - k, ri, t + r);
        sink.lineTo(ri, b - r);
        sink.cubicTo(ri, b - r + k, ri - r + k, b, ri - r, b);
        sink.lineTo(l + r, b);
        sink.cubicTo(l + r - k, b, l, b - r + k, l, b - r);
        sink.lineTo(l, t + r);
        sink.cubicTo(l, t + r - k, l + r - k, t, l + r, t);
        sink.close();
    }

    private static boolean circularRRectContainsPoint(
            float x, float y, float w, float h, float r, float px, float py) {
        final float ri = x + w, b = y + h;
        final float dx = px < x + r ? (x + r - px) : (px > ri - r ? (px - (ri - r)) : 0f);
        if (dx == 0f) return true;
        final float dy = py < y + r ? (y + r - py) : (py > b - r ? (py - (b - r)) : 0f);
        return dy == 0f || dx * dx + dy * dy <= r * r;
    }

    /**
     * Emits a closed clockwise G2 continuous rounded-rectangle contour via single-sourced
     * {@link BoxShapeNative#resolve(ByteBuffer, float, float, float, float, float, PathSink)}
     * ({@code nv_box_shape_resolve}, zero steady-state allocations). Falls back to circular arcs
     * when native JNI is not loaded.
     */
    public static void emitContinuousRRect(float x, float y, float w, float h, float radius, PathSink sink) {
        if (sink == null || !Float.isFinite(x) || !Float.isFinite(y) || !Float.isFinite(w) || !Float.isFinite(h)
                || w <= 0f || h <= 0f) {
            return;
        }
        final float r = clampRadius(w, h, radius);
        if (r <= 0f) {
            sink.moveTo(x, y); sink.lineTo(x + w, y); sink.lineTo(x + w, y + h); sink.lineTo(x, y + h); sink.close();
            return;
        }
        if (BoxShapeNative.hasTestBackend() || !nativeUnavailable) {
            try {
                if (BoxShapeNative.resolve(threadContinuousBuffer(r), x, y, w, h, 0f, sink)) {
                    return;
                }
            } catch (UnsatisfiedLinkError e) {
                nativeUnavailable = true;
            }
        }
        emitCircularRRect(x, y, w, h, r, sink);
    }

    /**
     * Evaluates whether point {@code (px, py)} lies inside a continuous rounded rectangle at
     * {@code (x, y, w, h)} with uniform corner {@code radius} via single-sourced
     * {@link BoxShapeNative#containsPoint(ByteBuffer, float, float, float, float)}. Falls back to
     * circular rounded-rect hit-testing when native JNI is not loaded.
     */
    public static boolean continuousRRectContainsPoint(
            float x, float y, float w, float h, float radius, float px, float py) {
        if (!Float.isFinite(x) || !Float.isFinite(y) || !Float.isFinite(w) || !Float.isFinite(h)
                || !Float.isFinite(px) || !Float.isFinite(py) || w <= 0f || h <= 0f) {
            return false;
        }
        if (px < x || px > x + w || py < y || py > y + h) return false;
        final float r = clampRadius(w, h, radius);
        if (r <= 0f) return true;
        if (BoxShapeNative.hasTestBackend() || !nativeUnavailable) {
            try {
                return BoxShapeNative.containsPoint(threadContinuousBuffer(r), px - x, py - y, w, h);
            } catch (UnsatisfiedLinkError e) {
                nativeUnavailable = true;
            }
        }
        return circularRRectContainsPoint(x, y, w, h, r, px, py);
    }
}
