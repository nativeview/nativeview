package io.github.nativeview.host;

/**
 * Shared pure-JVM G2 continuous corner path emitter ({@code border-curve: continuous}) and scroll
 * {@code fadingEdgeLength} stop math ({@code clip-path} shapes go through {@link BoxShapeNative}).
 * Used identically by Android Views and Jetpack Compose hosts.
 */
public final class ClipGeometry {
    private ClipGeometry() {}

    public static final float CONTINUOUS_EXTENSION = 1.528665f;
    private static final float MAX_CLOTHOID_RAD = (float) (27.0 * Math.PI / 180.0);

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

    /** Emits a closed clockwise G2 continuous rounded-rectangle contour (zero allocations). */
    public static void emitContinuousRRect(float x, float y, float w, float h, float radius, PathSink sink) {
        if (!Float.isFinite(x) || !Float.isFinite(y) || !Float.isFinite(w) || !Float.isFinite(h) || w <= 0f || h <= 0f) return;
        final float maxP = Math.min(w * 0.5f, h * 0.5f);
        final float r = Float.isFinite(radius) ? Math.max(0f, Math.min(radius, maxP)) : 0f;
        if (r <= 0f) {
            sink.moveTo(x, y); sink.lineTo(x + w, y); sink.lineTo(x + w, y + h); sink.lineTo(x, y + h); sink.close();
            return;
        }
        final float s = Math.max(0f, Math.min(1f, (maxP / r - 1f) / (CONTINUOUS_EXTENSION - 1f)));
        final float p, c1a, c1b, p1x, p1y, c2ax, c2ay, c2bx, c2by, p2x, p2y;
        final boolean circular = s <= 1e-4f;
        if (circular) {
            final float k = r * 0.5522848f;
            p = r; c1a = r; c1b = r; p1x = r; p1y = 0f;
            c2ax = r - k; c2ay = 0f; c2bx = 0f; c2by = r - k; p2x = 0f; p2y = r;
        } else {
            final float alpha = s * MAX_CLOTHOID_RAD;
            final float sinA = (float) Math.sin(alpha), cosA = (float) Math.cos(alpha);
            final float u1x = 1f - sinA, u1y = 1f - cosA;
            final float d = (float) Math.tan(alpha * 0.5f);
            final float xb = u1x + d * cosA;
            final float xa = xb + 1.5f * d * d / sinA;
            final float delta = (float) (Math.PI * 0.5) - 2f * alpha;
            final float arcK = (4f / 3f) * (float) Math.tan(delta * 0.25f);
            p = (1f + (CONTINUOUS_EXTENSION - 1f) * s) * r;
            c1a = xa * r; c1b = xb * r; p1x = u1x * r; p1y = u1y * r;
            c2ax = (u1x - arcK * cosA) * r; c2ay = (u1y + arcK * sinA) * r;
            c2bx = c2ay; c2by = c2ax; p2x = p1y; p2y = p1x;
        }
        final float l = x, t = y, ri = x + w, b = y + h;
        sink.moveTo(l + p, t);
        sink.lineTo(ri - p, t);
        emitCorner(sink, circular, p, c1a, c1b, p1x, p1y, c2ax, c2ay, c2bx, c2by, p2x, p2y, ri, t, -1f, 0f, 0f, 1f);
        sink.lineTo(ri, b - p);
        emitCorner(sink, circular, p, c1a, c1b, p1x, p1y, c2ax, c2ay, c2bx, c2by, p2x, p2y, ri, b, 0f, -1f, -1f, 0f);
        sink.lineTo(l + p, b);
        emitCorner(sink, circular, p, c1a, c1b, p1x, p1y, c2ax, c2ay, c2bx, c2by, p2x, p2y, l, b, 1f, 0f, 0f, -1f);
        sink.lineTo(l, t + p);
        emitCorner(sink, circular, p, c1a, c1b, p1x, p1y, c2ax, c2ay, c2bx, c2by, p2x, p2y, l, t, 0f, 1f, 1f, 0f);
        sink.close();
    }

    private static void emitCorner(
            PathSink sink, boolean circular, float p, float c1a, float c1b,
            float p1x, float p1y, float c2ax, float c2ay, float c2bx, float c2by, float p2x, float p2y,
            float ox, float oy, float ux, float uy, float vx, float vy) {
        if (circular) {
            sink.cubicTo(ox + ux * c2ax + vx * c2ay, oy + uy * c2ax + vy * c2ay,
                    ox + ux * c2bx + vx * c2by, oy + uy * c2bx + vy * c2by,
                    ox + ux * p2x + vx * p2y, oy + uy * p2x + vy * p2y);
        } else {
            sink.cubicTo(ox + ux * c1a, oy + uy * c1a, ox + ux * c1b, oy + uy * c1b,
                    ox + ux * p1x + vx * p1y, oy + uy * p1x + vy * p1y);
            sink.cubicTo(ox + ux * c2ax + vx * c2ay, oy + uy * c2ax + vy * c2ay,
                    ox + ux * c2bx + vx * c2by, oy + uy * c2bx + vy * c2by,
                    ox + ux * p2x + vx * p2y, oy + uy * p2x + vy * p2y);
            sink.cubicTo(ox + vx * c1b, oy + vy * c1b, ox + vx * c1a, oy + vy * c1a,
                    ox + vx * p, oy + vy * p);
        }
    }
}
