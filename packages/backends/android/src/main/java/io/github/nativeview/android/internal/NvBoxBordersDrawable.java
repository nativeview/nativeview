package io.github.nativeview.android.internal;

import android.graphics.Canvas;
import android.graphics.ColorFilter;
import android.graphics.DashPathEffect;
import android.graphics.Paint;
import android.graphics.Path;
import android.graphics.PixelFormat;
import android.graphics.Rect;
import android.graphics.RectF;
import android.graphics.drawable.Drawable;
import android.os.Build;

import io.github.nativeview.host.BackgroundFill;
import io.github.nativeview.host.BoxBorders;
import io.github.nativeview.host.Rgba;
import io.github.nativeview.host.generated.NvTables;

/**
 * Background + per-side / styled border drawable for Android Views when a node uses non-uniform
 * {@link BoxBorders} or a non-solid {@code BorderStyle} ({@code dashed}, {@code dotted},
 * {@code double}) on a rectangular or rounded box.
 */
final class NvBoxBordersDrawable extends Drawable {
    /** Single-entry cache avoiding per-frame {@link DashPathEffect} allocations on steady-state draws. */
    static final class DashCache {
        private int lastStyle = -1;
        private int lastWidthBits = 0;
        private DashPathEffect cached;

        void apply(Paint paint, int style, float strokePx, float dashPx, int argb, Paint.Join join) {
            paint.setColor(argb);
            paint.setStrokeWidth(strokePx);
            paint.setStrokeJoin(join);
            paint.setStrokeCap(style == NvTables.Values.BorderStyle.DOTTED ? Paint.Cap.ROUND : Paint.Cap.BUTT);
            if (style == NvTables.Values.BorderStyle.DASHED || style == NvTables.Values.BorderStyle.DOTTED) {
                final int bits = Float.floatToRawIntBits(dashPx);
                if (cached == null || lastStyle != style || lastWidthBits != bits) {
                    final float[] pat = BoxBorders.dashPattern(style, dashPx);
                    cached = pat != null ? new DashPathEffect(pat, 0f) : null;
                    lastStyle = style;
                    lastWidthBits = bits;
                }
                paint.setPathEffect(cached);
            } else {
                paint.setPathEffect(null);
            }
        }
    }

    static boolean sideVisible(float[] widthsPx, int[] colorsArgb, int[] styles, int i) {
        return widthsPx[i] > 0f && styles[i] != NvTables.Values.BorderStyle.NONE && (colorsArgb[i] >>> 24) != 0;
    }

    static void drawPerSide(
            Canvas canvas, Rect b, Paint fillPaint, Paint strokePaint, Path scratch, DashCache dash,
            float[] widthsPx, int[] colorsArgb, int[] styles, float density) {
        boolean allSolid = true;
        for (int i = 0; i < 4; i++) {
            if (sideVisible(widthsPx, colorsArgb, styles, i) && styles[i] != NvTables.Values.BorderStyle.SOLID) {
                allSolid = false;
                break;
            }
        }
        final float x0 = b.left, y0 = b.top, x1 = b.right, y1 = b.bottom;
        if (allSolid) {
            final float tw = sideVisible(widthsPx, colorsArgb, styles, 0) ? widthsPx[0] : 0f;
            final float rw = sideVisible(widthsPx, colorsArgb, styles, 1) ? widthsPx[1] : 0f;
            final float bw = sideVisible(widthsPx, colorsArgb, styles, 2) ? widthsPx[2] : 0f;
            final float lw = sideVisible(widthsPx, colorsArgb, styles, 3) ? widthsPx[3] : 0f;
            fillTrap(canvas, fillPaint, scratch, widthsPx, colorsArgb, styles, 0, x0, y0, x1, y0, x1 - rw, y0 + tw, x0 + lw, y0 + tw);
            fillTrap(canvas, fillPaint, scratch, widthsPx, colorsArgb, styles, 1, x1, y0, x1, y1, x1 - rw, y1 - bw, x1 - rw, y0 + tw);
            fillTrap(canvas, fillPaint, scratch, widthsPx, colorsArgb, styles, 2, x1, y1, x0, y1, x0 + lw, y1 - bw, x1 - rw, y1 - bw);
            fillTrap(canvas, fillPaint, scratch, widthsPx, colorsArgb, styles, 3, x0, y1, x0, y0, x0 + lw, y0 + tw, x0 + lw, y1 - bw);
        } else {
            final float minDoublePx = BoxBorders.DOUBLE_BORDER_MIN_WIDTH * density;
            strokeEdge(canvas, strokePaint, dash, widthsPx, colorsArgb, styles, minDoublePx, 0, x0, y0 + widthsPx[0] * 0.5f, x1, y0 + widthsPx[0] * 0.5f, 0f, 1f);
            strokeEdge(canvas, strokePaint, dash, widthsPx, colorsArgb, styles, minDoublePx, 1, x1 - widthsPx[1] * 0.5f, y0, x1 - widthsPx[1] * 0.5f, y1, 1f, 0f);
            strokeEdge(canvas, strokePaint, dash, widthsPx, colorsArgb, styles, minDoublePx, 2, x0, y1 - widthsPx[2] * 0.5f, x1, y1 - widthsPx[2] * 0.5f, 0f, 1f);
            strokeEdge(canvas, strokePaint, dash, widthsPx, colorsArgb, styles, minDoublePx, 3, x0 + widthsPx[3] * 0.5f, y0, x0 + widthsPx[3] * 0.5f, y1, 1f, 0f);
        }
    }

    private static void fillTrap(
            Canvas c, Paint fillPaint, Path scratch, float[] widthsPx, int[] colorsArgb, int[] styles,
            int i, float ax, float ay, float bx, float by, float cx, float cy, float dx, float dy) {
        if (!sideVisible(widthsPx, colorsArgb, styles, i)) return;
        scratch.rewind();
        scratch.moveTo(ax, ay); scratch.lineTo(bx, by); scratch.lineTo(cx, cy); scratch.lineTo(dx, dy); scratch.close();
        fillPaint.setColor(colorsArgb[i]);
        c.drawPath(scratch, fillPaint);
    }

    private static void strokeEdge(
            Canvas c, Paint strokePaint, DashCache dash, float[] widthsPx, int[] colorsArgb, int[] styles,
            float minDoublePx, int i, float ax, float ay, float bx, float by, float nx, float ny) {
        if (!sideVisible(widthsPx, colorsArgb, styles, i)) return;
        final float w = widthsPx[i];
        if (styles[i] == NvTables.Values.BorderStyle.DOUBLE && w >= minDoublePx) {
            final float band = w / 3f;
            final float off = (w - band) * 0.5f;
            dash.apply(strokePaint, NvTables.Values.BorderStyle.SOLID, band, band, colorsArgb[i], Paint.Join.MITER);
            c.drawLine(ax - nx * off, ay - ny * off, bx - nx * off, by - ny * off, strokePaint);
            c.drawLine(ax + nx * off, ay + ny * off, bx + nx * off, by + ny * off, strokePaint);
            return;
        }
        dash.apply(strokePaint, styles[i], w, w, colorsArgb[i], Paint.Join.MITER);
        c.drawLine(ax, ay, bx, by, strokePaint);
    }

    private final Paint fillPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint strokePaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final RectF rect = new RectF();
    private final Path path = new Path();
    private final Path scratch = new Path();
    private final DashCache dash = new DashCache();
    private final NvBackgroundFillPainter bgPainter = new NvBackgroundFillPainter();

    private boolean initialized;
    private boolean continuous;
    private float radiusPx;
    private float density = 1f;
    private final float[] widthsPx = new float[4];
    private final int[] colorsArgb = new int[4];
    private final int[] styles = new int[4];
    private boolean uniform;

    NvBoxBordersDrawable() {
        fillPaint.setStyle(Paint.Style.FILL);
        strokePaint.setStyle(Paint.Style.STROKE);
    }

    void update(
            BackgroundFill fill, int bgArgb, long bgWide, boolean hasWideBg,
            float radiusPx, boolean continuous, BoxBorders.Resolved rb, float density) {
        final float d = Float.isFinite(density) && density > 0f ? density : 1f;
        final boolean nextUniform = rb.isUniformBorder();
        boolean changed = !initialized
                || !bgPainter.equalsState(fill, bgArgb, bgWide, hasWideBg)
                || this.continuous != continuous
                || this.uniform != nextUniform
                || Float.floatToRawIntBits(this.radiusPx) != Float.floatToRawIntBits(radiusPx)
                || Float.floatToRawIntBits(this.density) != Float.floatToRawIntBits(d);
        for (int i = 0; i < 4; i++) {
            final float wp = rb.widths[i] * d;
            final int ca = Rgba.toArgb(rb.colors[i]);
            final int st = rb.styles[i];
            if (Float.floatToRawIntBits(this.widthsPx[i]) != Float.floatToRawIntBits(wp)
                    || this.colorsArgb[i] != ca || this.styles[i] != st) {
                changed = true;
            }
            this.widthsPx[i] = wp;
            this.colorsArgb[i] = ca;
            this.styles[i] = st;
        }
        if (!changed) return;
        initialized = true;
        bgPainter.update(fill, bgArgb, bgWide, hasWideBg);
        this.radiusPx = radiusPx;
        this.continuous = continuous;
        this.density = d;
        this.uniform = nextUniform;
        invalidateSelf();
    }

    @Override
    public void draw(Canvas canvas) {
        final Rect b = getBounds();
        final float w = b.width(), h = b.height();
        if (!(w > 0f) || !(h > 0f)) return;
        rect.set(b.left, b.top, b.right, b.bottom);
        path.rewind();
        if (continuous && radiusPx > 0f) {
            NvBoxViews.buildRRectPath(path, rect, rect.left, rect.top, w, h, radiusPx, true);
        } else if (radiusPx > 0f) {
            path.addRoundRect(rect, radiusPx, radiusPx, Path.Direction.CW);
        } else {
            path.addRect(rect, Path.Direction.CW);
        }
        bgPainter.paint(canvas, path, b, w, h);

        if (uniform) {
            final float bw = widthsPx[0];
            final int col = colorsArgb[0];
            final int st = styles[0];
            if (!(bw > 0f) || st == NvTables.Values.BorderStyle.NONE || (col >>> 24) == 0) return;
            if (st == NvTables.Values.BorderStyle.DOUBLE && bw >= BoxBorders.DOUBLE_BORDER_MIN_WIDTH * density) {
                final float band = bw / 3f;
                dash.apply(strokePaint, NvTables.Values.BorderStyle.SOLID, band, band, col, Paint.Join.MITER);
                drawInsetStroke(canvas, b, band * 0.5f);
                drawInsetStroke(canvas, b, bw - band * 0.5f);
            } else {
                dash.apply(strokePaint, st, bw, bw, col, Paint.Join.MITER);
                drawInsetStroke(canvas, b, bw * 0.5f);
            }
            return;
        }

        if (radiusPx > 0f) {
            final int saved = canvas.save();
            try {
                canvas.clipPath(path);
                drawPerSide(canvas, b, fillPaint, strokePaint, scratch, dash, widthsPx, colorsArgb, styles, density);
            } finally {
                canvas.restoreToCount(saved);
            }
        } else {
            drawPerSide(canvas, b, fillPaint, strokePaint, scratch, dash, widthsPx, colorsArgb, styles, density);
        }
    }

    private void drawInsetStroke(Canvas canvas, Rect b, float inset) {
        final float sw = b.width() - 2f * inset, sh = b.height() - 2f * inset;
        if (!(sw > 0f) || !(sh > 0f)) return;
        final float r = Math.max(0f, radiusPx - inset);
        if (continuous && r > 0f) {
            NvBoxViews.buildRRectPath(scratch, rect, b.left + inset, b.top + inset, sw, sh, r, true);
            canvas.drawPath(scratch, strokePaint);
        } else {
            rect.set(b.left + inset, b.top + inset, b.right - inset, b.bottom - inset);
            if (r > 0f) canvas.drawRoundRect(rect, r, r, strokePaint);
            else canvas.drawRect(rect, strokePaint);
        }
    }

    @Override public void setAlpha(int alpha) { bgPainter.setAlpha(alpha); fillPaint.setAlpha(alpha); strokePaint.setAlpha(alpha); }
    @Override public void setColorFilter(ColorFilter cf) { bgPainter.setColorFilter(cf); fillPaint.setColorFilter(cf); strokePaint.setColorFilter(cf); }
    @SuppressWarnings("deprecation")
    @Override public int getOpacity() { return PixelFormat.TRANSLUCENT; }
}
