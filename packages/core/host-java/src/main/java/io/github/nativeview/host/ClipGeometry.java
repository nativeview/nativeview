package io.github.nativeview.host;

import io.github.nativeview.host.generated.NvTables;

import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.util.Arrays;

/**
 * Shared pure-JVM clip-path wire codec ({@code nv.res.clip_path}), G2 continuous corner path
 * emitter ({@code border-curve: continuous}), and scroll {@code fadingEdgeLength} stop math.
 * Used identically by Android Views and Jetpack Compose hosts.
 */
public final class ClipGeometry {
    private ClipGeometry() {}

    public static final Key64 CLIP_PATH_KIND = NvTables.Visual.CLIP_PATH_RESOURCE_KIND;
    public static final float CONTINUOUS_EXTENSION = 1.528665f;
    private static final float MAX_CLOTHOID_RAD = (float) (27.0 * Math.PI / 180.0);
    private static final float INV_SQRT_2 = 0.7071067811865475f;

    /** Zero-allocation callback sink for {@link #emitContinuousRRect}. */
    public interface PathSink {
        void moveTo(float x, float y);
        void lineTo(float x, float y);
        void cubicTo(float c1x, float c1y, float c2x, float c2y, float x, float y);
        void close();
    }

    /** Decoded {@code nv.res.clip_path} matching {@code nativeview_tables::ClipShape}. */
    public static final class ClipShape {
        public static final int KIND_NONE = 0;
        public static final int KIND_INSET = 1;
        public static final int KIND_CIRCLE = 2;
        public static final int KIND_ELLIPSE = 3;
        public static final int KIND_POLYGON = 4;

        public final int kind;
        public final float a, b, c, d, radius;
        public final float[] points; // interleaved (x0, y0, ...) for KIND_POLYGON

        public ClipShape(int kind, float a, float b, float c, float d, float radius, float[] points) {
            this.kind = kind;
            this.a = a; this.b = b; this.c = c; this.d = d; this.radius = radius;
            this.points = points;
        }

        public boolean isActive() { return kind != KIND_NONE; }

        public static float resolveCircleRadiusPx(float radiusNorm, float w, float h) {
            if (!Float.isFinite(radiusNorm) || !Float.isFinite(w) || !Float.isFinite(h) || radiusNorm <= 0f) return 0f;
            return radiusNorm * (float) Math.hypot(Math.max(0f, w), Math.max(0f, h)) * INV_SQRT_2;
        }

        public static ClipShape decode(ByteBuffer raw) {
            if (raw == null) return null;
            final ByteBuffer b = raw.duplicate().order(ByteOrder.LITTLE_ENDIAN);
            final int rem = b.remaining();
            if ((rem & 3) != 0 || rem < 4) return null;
            final int tag = b.getInt();
            switch (tag) {
                case KIND_NONE:
                    return b.remaining() == 0 ? new ClipShape(KIND_NONE, 0f, 0f, 0f, 0f, 0f, null) : null;
                case KIND_INSET: {
                    if (b.remaining() != 20) return null;
                    final float t = b.getFloat(), r = b.getFloat(), bot = b.getFloat(), l = b.getFloat(), rad = b.getFloat();
                    if (!Float.isFinite(t) || !Float.isFinite(r) || !Float.isFinite(bot) || !Float.isFinite(l)
                            || !Float.isFinite(rad) || rad < 0f) return null;
                    return new ClipShape(KIND_INSET, t, r, bot, l, rad, null);
                }
                case KIND_CIRCLE: {
                    if (b.remaining() != 12) return null;
                    final float cx = b.getFloat(), cy = b.getFloat(), rad = b.getFloat();
                    if (!Float.isFinite(cx) || !Float.isFinite(cy) || !Float.isFinite(rad) || rad < 0f) return null;
                    return new ClipShape(KIND_CIRCLE, cx, cy, rad, 0f, 0f, null);
                }
                case KIND_ELLIPSE: {
                    if (b.remaining() != 16) return null;
                    final float cx = b.getFloat(), cy = b.getFloat(), rx = b.getFloat(), ry = b.getFloat();
                    if (!Float.isFinite(cx) || !Float.isFinite(cy) || !Float.isFinite(rx) || !Float.isFinite(ry)
                            || rx < 0f || ry < 0f) return null;
                    return new ClipShape(KIND_ELLIPSE, cx, cy, rx, ry, 0f, null);
                }
                case KIND_POLYGON: {
                    if (b.remaining() < 4) return null;
                    final int n = b.getInt();
                    if (n < 0 || n > 4096 || b.remaining() != n * 8) return null;
                    final float[] pts = new float[n * 2];
                    for (int i = 0; i < pts.length; i++) {
                        final float v = b.getFloat();
                        if (!Float.isFinite(v)) return null;
                        pts[i] = v;
                    }
                    return new ClipShape(KIND_POLYGON, 0f, 0f, 0f, 0f, 0f, pts);
                }
                default: return null;
            }
        }

        public byte[] encode() {
            final int words = kind == KIND_NONE ? 1 : kind == KIND_INSET ? 6 : kind == KIND_CIRCLE ? 4
                    : kind == KIND_ELLIPSE ? 5 : 2 + (points == null ? 0 : points.length);
            final ByteBuffer b = ByteBuffer.allocate(words * 4).order(ByteOrder.LITTLE_ENDIAN);
            b.putInt(kind);
            switch (kind) {
                case KIND_INSET: b.putFloat(a).putFloat(bVal()).putFloat(c).putFloat(d).putFloat(radius); break;
                case KIND_CIRCLE: b.putFloat(a).putFloat(bVal()).putFloat(c); break;
                case KIND_ELLIPSE: b.putFloat(a).putFloat(bVal()).putFloat(c).putFloat(d); break;
                case KIND_POLYGON: {
                    final int count = points == null ? 0 : points.length / 2;
                    b.putInt(count);
                    if (points != null) for (int i = 0; i < count * 2; i++) b.putFloat(points[i]);
                    break;
                }
                default: break;
            }
            return b.array();
        }

        private float bVal() { return b; }

        @Override public boolean equals(Object o) {
            if (this == o) return true;
            if (!(o instanceof ClipShape)) return false;
            final ClipShape s = (ClipShape) o;
            return kind == s.kind
                    && Float.floatToIntBits(a) == Float.floatToIntBits(s.a)
                    && Float.floatToIntBits(b) == Float.floatToIntBits(s.b)
                    && Float.floatToIntBits(c) == Float.floatToIntBits(s.c)
                    && Float.floatToIntBits(d) == Float.floatToIntBits(s.d)
                    && Float.floatToIntBits(radius) == Float.floatToIntBits(s.radius)
                    && Arrays.equals(points, s.points);
        }

        @Override public int hashCode() {
            int h = kind;
            h = 31 * h + Float.floatToIntBits(a);
            h = 31 * h + Float.floatToIntBits(b);
            h = 31 * h + Float.floatToIntBits(c);
            h = 31 * h + Float.floatToIntBits(d);
            h = 31 * h + Float.floatToIntBits(radius);
            return 31 * h + Arrays.hashCode(points);
        }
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
