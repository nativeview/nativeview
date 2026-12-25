package io.github.nativeview.android.internal;

import android.graphics.Canvas;
import android.graphics.Paint;
import android.graphics.Path;
import android.graphics.RectF;

import io.github.nativeview.host.BoxShapeNative;
import io.github.nativeview.host.ClipGeometry;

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

    /** Writes the {@code nv.res.box_shape} at {@code (x, y, w, h)} px into {@code out}; {@code false} when nothing is left. */
    public static boolean shapePath(
            Path out, byte[] shape, float x, float y, float w, float h, float insetPx, float density) {
        out.rewind();
        out.setFillType(Path.FillType.EVEN_ODD);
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
}
