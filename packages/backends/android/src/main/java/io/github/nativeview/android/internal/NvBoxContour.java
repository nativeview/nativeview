package io.github.nativeview.android.internal;

import android.graphics.Canvas;
import android.graphics.Paint;
import android.graphics.Path;
import android.graphics.RectF;

import io.github.nativeview.host.BoxShapeNative;
import io.github.nativeview.host.ClipGeometry;

import java.nio.ByteBuffer;

/**
 * One contour of a {@link NvBoxOutline}: the outline itself, inset (padding box, stroke center
 * lines), or outset (focus ring). It resolves once per geometry, so steady frames build no path;
 * rectangles and circular corners draw without one.
 */
public final class NvBoxContour {
    private static final class Sink implements BoxShapeNative.PathSink {
        Path target;
        @Override public void moveTo(float x, float y) { target.moveTo(x, y); }
        @Override public void lineTo(float x, float y) { target.lineTo(x, y); }
        @Override public void cubicTo(float ax, float ay, float bx, float by, float x, float y) { target.cubicTo(ax, ay, bx, by, x, y); }
        @Override public void close() { target.close(); }
    }

    private static final ThreadLocal<Sink> SINK = ThreadLocal.withInitial(Sink::new);

    /** Zero-allocation horizontal ray-casting sink with adaptive de Casteljau cubic subdivision. */
    private static final class RaySink implements BoxShapeNative.PathSink {
        private static final int MAX_DEPTH = 12;
        /** Chord-deviation threshold: max |B(t) - L(t)| <= 0.25 * sqrt(errSq) <= 0.005 px. */
        private static final float FLAT_ERR_SQ = 0.0004f;
        private final float[] stack = new float[(MAX_DEPTH + 4) * 8];
        private final int[] depths = new int[MAX_DEPTH + 4];
        private float px, py, startX, startY, curX, curY;
        private int winding, evenOdd;

        void reset(float px, float py) {
            this.px = px; this.py = py;
            startX = 0f; startY = 0f; curX = 0f; curY = 0f;
            winding = 0; evenOdd = 0;
        }

        boolean insideNonZero() { return winding != 0; }
        boolean insideEvenOdd() { return (evenOdd & 1) != 0; }

        @Override public void moveTo(float x, float y) { startX = x; startY = y; curX = x; curY = y; }

        @Override public void lineTo(float x, float y) { segment(curX, curY, x, y); curX = x; curY = y; }

        @Override public void cubicTo(float ax, float ay, float bx, float by, float x, float y) {
            final float x0 = curX, y0 = curY;
            curX = x; curY = y;
            if (!hitsRayBbox(x0, y0, ax, ay, bx, by, x, y)) return;
            int sp = push(0, x0, y0, ax, ay, bx, by, x, y, 0);
            while (sp > 0) {
                sp--;
                final int base = sp * 8, depth = depths[sp];
                final float p0x = stack[base], p0y = stack[base + 1];
                final float p1x = stack[base + 2], p1y = stack[base + 3];
                final float p2x = stack[base + 4], p2y = stack[base + 5];
                final float p3x = stack[base + 6], p3y = stack[base + 7];
                final float ux = 3f * p1x - 2f * p0x - p3x, uy = 3f * p1y - 2f * p0y - p3y;
                final float vx = 3f * p2x - 2f * p3x - p0x, vy = 3f * p2y - 2f * p3y - p0y;
                if (depth >= MAX_DEPTH || Math.max(ux * ux + uy * uy, vx * vx + vy * vy) <= FLAT_ERR_SQ) {
                    segment(p0x, p0y, p3x, p3y);
                    continue;
                }
                final float x01 = 0.5f * (p0x + p1x), y01 = 0.5f * (p0y + p1y);
                final float x12 = 0.5f * (p1x + p2x), y12 = 0.5f * (p1y + p2y);
                final float x23 = 0.5f * (p2x + p3x), y23 = 0.5f * (p2y + p3y);
                final float x012 = 0.5f * (x01 + x12), y012 = 0.5f * (y01 + y12);
                final float x123 = 0.5f * (x12 + x23), y123 = 0.5f * (y12 + y23);
                final float mx = 0.5f * (x012 + x123), my = 0.5f * (y012 + y123);
                if (hitsRayBbox(mx, my, x123, y123, x23, y23, p3x, p3y)) {
                    sp = push(sp, mx, my, x123, y123, x23, y23, p3x, p3y, depth + 1);
                }
                if (hitsRayBbox(p0x, p0y, x01, y01, x012, y012, mx, my)) {
                    sp = push(sp, p0x, p0y, x01, y01, x012, y012, mx, my, depth + 1);
                }
            }
        }

        private boolean hitsRayBbox(
                float x0, float y0, float x1, float y1, float x2, float y2, float x3, float y3) {
            final float minY = Math.min(Math.min(y0, y1), Math.min(y2, y3));
            final float maxY = Math.max(Math.max(y0, y1), Math.max(y2, y3));
            final float maxX = Math.max(Math.max(x0, x1), Math.max(x2, x3));
            return py >= minY && py <= maxY && maxX > px;
        }

        private int push(
                int sp, float x0, float y0, float x1, float y1, float x2, float y2, float x3, float y3, int depth) {
            final int base = sp * 8;
            stack[base] = x0; stack[base + 1] = y0;
            stack[base + 2] = x1; stack[base + 3] = y1;
            stack[base + 4] = x2; stack[base + 5] = y2;
            stack[base + 6] = x3; stack[base + 7] = y3;
            depths[sp] = depth;
            return sp + 1;
        }

        @Override public void close() {
            if (curX != startX || curY != startY) {
                segment(curX, curY, startX, startY);
                curX = startX; curY = startY;
            }
        }

        private void segment(float x0, float y0, float x1, float y1) {
            if (y0 <= py) {
                if (y1 > py && x0 + (py - y0) * (x1 - x0) / (y1 - y0) > px) { winding++; evenOdd ^= 1; }
            } else if (y1 <= py && x0 + (py - y0) * (x1 - x0) / (y1 - y0) > px) {
                winding--; evenOdd ^= 1;
            }
        }
    }

    private static final ThreadLocal<RaySink> RAY_SINK = ThreadLocal.withInitial(RaySink::new);

    /**
     * Exact zero-allocation point-in-contour test matching {@link #build()} and {@link #clip(Canvas)}
     * for rectangles, circular corners, per-side inset elliptical corners, G2 continuous corners,
     * and outer or inset {@code nv.res.box_shape} contours.
     */
    public static boolean containsContour(
            byte[] shape, float radiusPx, boolean continuous, float density,
            float x, float y, float w, float h,
            float top, float right, float bottom, float left,
            float px, float py) {
        final float rl = x + left, rt = y + top, rr = x + w - right, rb = y + h - bottom;
        final float rw = rr - rl, rh = rb - rt;
        if (!(w > 0f) || !(h > 0f) || !(rw > 0f) || !(rh > 0f)) return false;
        final float d = Float.isFinite(density) && density > 0f ? density : 1f;
        final boolean uniform = top == right && top == bottom && top == left;
        if (shape != null) {
            if (px < x || py < y || px > x + w || py > y + h) return false;
            final float inset = uniform ? top : Math.max(Math.max(top, right), Math.max(bottom, left));
            if (inset == 0f) return BoxShapeNative.containsPointScaled(shape, px - x, py - y, w, h, d);
            final RaySink ray = RAY_SINK.get();
            ray.reset(px, py);
            return BoxShapeNative.resolveScaled(shape, x, y, w, h, inset, d, ray)
                    && (BoxShapeNative.isNonZeroFillRule(shape) ? ray.insideNonZero() : ray.insideEvenOdd());
        }
        if (px < rl || py < rt || px > rr || py > rb) return false;
        final float r = Float.isFinite(radiusPx) && radiusPx > 0f ? Math.min(radiusPx, 0.5f * Math.min(w, h)) : 0f;
        if (r <= 0f) return true;
        if (!uniform) {
            float rxTL = Math.max(0f, r - left), ryTL = Math.max(0f, r - top);
            float rxTR = Math.max(0f, r - right), ryTR = Math.max(0f, r - top);
            float rxBR = Math.max(0f, r - right), ryBR = Math.max(0f, r - bottom);
            float rxBL = Math.max(0f, r - left), ryBL = Math.max(0f, r - bottom);
            float scale = 1f;
            if (rxTL + rxTR > rw) scale = Math.min(scale, rw / (rxTL + rxTR));
            if (rxBL + rxBR > rw) scale = Math.min(scale, rw / (rxBL + rxBR));
            if (ryTL + ryBL > rh) scale = Math.min(scale, rh / (ryTL + ryBL));
            if (ryTR + ryBR > rh) scale = Math.min(scale, rh / (ryTR + ryBR));
            rxTL *= scale; ryTL *= scale; rxTR *= scale; ryTR *= scale;
            rxBR *= scale; ryBR *= scale; rxBL *= scale; ryBL *= scale;
            if (rxTL > 0f && ryTL > 0f && px < rl + rxTL && py < rt + ryTL) {
                final float dx = (rl + rxTL - px) / rxTL, dy = (rt + ryTL - py) / ryTL;
                return dx * dx + dy * dy <= 1f;
            }
            if (rxTR > 0f && ryTR > 0f && px > rr - rxTR && py < rt + ryTR) {
                final float dx = (px - (rr - rxTR)) / rxTR, dy = (rt + ryTR - py) / ryTR;
                return dx * dx + dy * dy <= 1f;
            }
            if (rxBR > 0f && ryBR > 0f && px > rr - rxBR && py > rb - ryBR) {
                final float dx = (px - (rr - rxBR)) / rxBR, dy = (py - (rb - ryBR)) / ryBR;
                return dx * dx + dy * dy <= 1f;
            }
            if (rxBL > 0f && ryBL > 0f && px < rl + rxBL && py > rb - ryBL) {
                final float dx = (rl + rxBL - px) / rxBL, dy = (py - (rb - ryBL)) / ryBL;
                return dx * dx + dy * dy <= 1f;
            }
            return true;
        }
        final float rIn = Math.max(0f, r - top);
        if (rIn <= 0f) return true;
        if (!continuous) {
            final float rc = Math.min(rIn, 0.5f * Math.min(rw, rh));
            final float dx = px < rl + rc ? (rl + rc - px) : (px > rr - rc ? (px - (rr - rc)) : 0f);
            if (dx == 0f) return true;
            final float dy = py < rt + rc ? (rt + rc - py) : (py > rb - rc ? (py - (rb - rc)) : 0f);
            return dy == 0f || dx * dx + dy * dy <= rc * rc;
        }
        final float p = Math.min(rIn * ClipGeometry.CONTINUOUS_EXTENSION, 0.5f * Math.min(rw, rh));
        if ((px >= rl + p && px <= rr - p) || (py >= rt + p && py <= rb - p)) return true;
        final RaySink ray = RAY_SINK.get();
        ray.reset(px, py);
        ClipGeometry.emitContinuousRRect(rl, rt, rw, rh, rIn, ray);
        return ray.insideNonZero();
    }

    /** Writes the {@code nv.res.box_shape} at {@code (x, y, w, h)} px into {@code out}; {@code false} when nothing is left. */
    public static boolean shapePath(
            Path out, byte[] shape, float x, float y, float w, float h, float insetPx, float density) {
        out.rewind();
        out.setFillType(BoxShapeNative.isNonZeroFillRule(shape) ? Path.FillType.WINDING : Path.FillType.EVEN_ODD);
        if (shape == null || !(w > 0f) || !(h > 0f) || !Float.isFinite(density) || !(density > 0f)) return false;
        final Sink sink = SINK.get();
        final Path outer = sink.target;
        sink.target = out;
        try {
            final boolean ok = BoxShapeNative.resolveScaled(shape, x, y, w, h, insetPx, density, sink);
            if (!ok) out.rewind();
            return ok;
        } finally {
            sink.target = outer;
        }
    }

    /** Zero-copy {@link ByteBuffer} variant of {@link #shapePath(Path, byte[], float, float, float, float, float, float)}. */
    public static boolean shapePath(
            Path out, ByteBuffer shape, float x, float y, float w, float h, float insetPx, float density) {
        out.rewind();
        out.setFillType(BoxShapeNative.isNonZeroFillRule(shape) ? Path.FillType.WINDING : Path.FillType.EVEN_ODD);
        if (shape == null || !shape.hasRemaining() || !(w > 0f) || !(h > 0f)
                || !Float.isFinite(density) || !(density > 0f)) {
            return false;
        }
        final Sink sink = SINK.get();
        final Path outer = sink.target;
        sink.target = out;
        try {
            final boolean ok = BoxShapeNative.resolveScaled(shape, x, y, w, h, insetPx, density, sink);
            if (!ok) out.rewind();
            return ok;
        } finally {
            sink.target = outer;
        }
    }

    /** Writes a rounded rectangle with continuous (G2) corners into {@code out}. */
    public static void continuousPath(Path out, float x, float y, float w, float h, float radius) {
        out.rewind();
        final Sink sink = SINK.get();
        final Path outer = sink.target;
        sink.target = out;
        try {
            ClipGeometry.emitContinuousRRect(x, y, w, h, radius, sink);
        } finally {
            sink.target = outer;
        }
    }

    /** Created on first need: most boxes are drawn without one. */
    private Path path;
    private final RectF rect = new RectF();
    private NvBoxOutline outline;
    private float x, y, w, h, top, right, bottom, left;
    private boolean present;
    /** Radius of circular corners drawn without a path; negative when only {@link #path} describes the contour. */
    private float radius;
    private boolean pathBuilt;

    /** Resolves the contour {@code insetPx} inside (outside when negative) the box at {@code (x, y, w, h)}. */
    public boolean resolve(NvBoxOutline outline, float x, float y, float w, float h, float insetPx) {
        return resolve(outline, x, y, w, h, insetPx, insetPx, insetPx, insetPx);
    }

    /** As above with one inset per side; {@code false} when no area is left, and then nothing draws. */
    public boolean resolve(
            NvBoxOutline outline, float x, float y, float w, float h,
            float top, float right, float bottom, float left) {
        if (this.outline == outline && this.x == x && this.y == y && this.w == w && this.h == h
                && this.top == top && this.right == right && this.bottom == bottom && this.left == left) {
            return present;
        }
        this.outline = outline;
        this.x = x; this.y = y; this.w = w; this.h = h;
        this.top = top; this.right = right; this.bottom = bottom; this.left = left;
        present = build();
        return present;
    }

    private boolean build() {
        pathBuilt = false;
        radius = 0f;
        rect.set(x + left, y + top, x + w - right, y + h - bottom);
        if (!(w > 0f) || !(h > 0f) || !(rect.width() > 0f) || !(rect.height() > 0f)) return false;
        final boolean uniform = top == right && top == bottom && top == left;
        if (outline.shape != null) {
            radius = -1f;
            pathBuilt = true;
            // The shape kernel insets evenly; the widest side keeps children off every border.
            final float inset = uniform ? top : Math.max(Math.max(top, right), Math.max(bottom, left));
            return shapePath(emptyPath(), outline.shape, x, y, w, h, inset, outline.density);
        }
        final float r = Math.min(outline.radiusPx, 0.5f * Math.min(w, h));
        if (r <= 0f) return true;
        if (!uniform) {
            radius = -1f;
            pathBuilt = true;
            emptyPath().addRoundRect(rect, new float[] {
                    Math.max(0f, r - left), Math.max(0f, r - top), Math.max(0f, r - right), Math.max(0f, r - top),
                    Math.max(0f, r - right), Math.max(0f, r - bottom), Math.max(0f, r - left), Math.max(0f, r - bottom),
            }, Path.Direction.CW);
            return true;
        }
        radius = Math.max(0f, r - top);
        if (outline.continuous && radius > 0f) {
            continuousPath(emptyPath(), rect.left, rect.top, rect.width(), rect.height(), radius);
            radius = -1f;
            pathBuilt = true;
        }
        return true;
    }

    private Path emptyPath() {
        if (path == null) path = new Path();
        path.rewind();
        path.setFillType(Path.FillType.WINDING);
        return path;
    }

    /** Bounds of a contour without a {@code border_shape}. */
    public RectF rect() { return rect; }

    /** Radius of circular corners, {@code 0} for a rectangle, negative when only {@link #path} describes it. */
    public float cornerRadius() { return radius; }

    /** The contour as a path (built on first use for rectangles and circular corners). */
    public Path path() {
        if (!pathBuilt) {
            if (radius > 0f) emptyPath().addRoundRect(rect, radius, radius, Path.Direction.CW);
            else emptyPath().addRect(rect, Path.Direction.CW);
            pathBuilt = true;
        }
        return path;
    }

    /** Fills or strokes the contour. */
    public void draw(Canvas canvas, Paint paint) {
        if (!present) return;
        if (radius < 0f) canvas.drawPath(path, paint);
        else if (radius > 0f) canvas.drawRoundRect(rect, radius, radius, paint);
        else canvas.drawRect(rect, paint);
    }

    /** Clips to the contour (to nothing when no area is left). */
    public void clip(Canvas canvas) {
        if (!present) canvas.clipRect(0f, 0f, 0f, 0f);
        else if (radius == 0f) canvas.clipRect(rect);
        else canvas.clipPath(path());
    }

    /** Exact zero-allocation point containment test for this resolved contour. */
    public boolean contains(float px, float py) {
        return present && containsContour(
                outline.shape, outline.radiusPx, outline.continuous, outline.density,
                x, y, w, h, top, right, bottom, left, px, py);
    }
}
