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
    private final Paint fillPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint strokePaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final RectF rect = new RectF();
    private final Path path = new Path();
    private final NvBackgroundFillPainter bgPainter = new NvBackgroundFillPainter();

    private boolean continuous;
    private float radiusPx;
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
        bgPainter.update(fill, bgArgb, bgWide, hasWideBg);
        this.radiusPx = radiusPx;
        this.continuous = continuous;
        this.uniform = rb.isUniformBorder();
        for (int i = 0; i < 4; i++) {
            this.widthsPx[i] = rb.widths[i] * density;
            this.colorsArgb[i] = Rgba.toArgb(rb.colors[i]);
            this.styles[i] = rb.styles[i];
        }
        invalidateSelf();
    }

    private void configureStroke(int style, float wPx, int argb) {
        strokePaint.setColor(argb);
        strokePaint.setStrokeWidth(wPx);
        strokePaint.setStrokeCap(style == NvTables.Values.BorderStyle.DOTTED ? Paint.Cap.ROUND : Paint.Cap.BUTT);
        final float[] pat = BoxBorders.dashPattern(style, wPx);
        strokePaint.setPathEffect(pat != null ? new DashPathEffect(pat, 0f) : null);
    }

    @Override
    public void draw(Canvas canvas) {
        final Rect b = getBounds();
        final float w = b.width(), h = b.height();
        if (!(w > 0f) || !(h > 0f)) return;
        rect.set(b.left, b.top, b.right, b.bottom);
        path.reset();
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
            if (st == NvTables.Values.BorderStyle.DOUBLE && bw >= 3f) {
                final float band = Math.max(1f, (float) Math.floor(bw / 3f));
                strokePaint.setPathEffect(null);
                strokePaint.setColor(col);
                strokePaint.setStrokeWidth(band);
                for (float inset : new float[]{band * 0.5f, bw - band * 0.5f}) {
                    drawInsetStroke(canvas, b, inset);
                }
            } else {
                configureStroke(st, bw, col);
                drawInsetStroke(canvas, b, bw * 0.5f);
            }
            return;
        }

        boolean allSolid = true;
        for (int i = 0; i < 4; i++) {
            if (widthsPx[i] > 0f && styles[i] != NvTables.Values.BorderStyle.NONE
                    && (colorsArgb[i] >>> 24) != 0 && styles[i] != NvTables.Values.BorderStyle.SOLID) {
                allSolid = false;
                break;
            }
        }
        final float x0 = b.left, y0 = b.top, x1 = b.right, y1 = b.bottom;
        if (allSolid) {
            final float tw = sideVis(0) ? widthsPx[0] : 0f;
            final float rw = sideVis(1) ? widthsPx[1] : 0f;
            final float bw = sideVis(2) ? widthsPx[2] : 0f;
            final float lw = sideVis(3) ? widthsPx[3] : 0f;
            fillTrap(canvas, 0, x0, y0, x1, y0, x1 - rw, y0 + tw, x0 + lw, y0 + tw);
            fillTrap(canvas, 1, x1, y0, x1, y1, x1 - rw, y1 - bw, x1 - rw, y0 + tw);
            fillTrap(canvas, 2, x1, y1, x0, y1, x0 + lw, y1 - bw, x1 - rw, y1 - bw);
            fillTrap(canvas, 3, x0, y1, x0, y0, x0 + lw, y0 + tw, x0 + lw, y1 - bw);
        } else {
            strokeEdge(canvas, 0, x0, y0 + widthsPx[0] * 0.5f, x1, y0 + widthsPx[0] * 0.5f, 0f, 1f);
            strokeEdge(canvas, 1, x1 - widthsPx[1] * 0.5f, y0, x1 - widthsPx[1] * 0.5f, y1, 1f, 0f);
            strokeEdge(canvas, 2, x0, y1 - widthsPx[2] * 0.5f, x1, y1 - widthsPx[2] * 0.5f, 0f, 1f);
            strokeEdge(canvas, 3, x0 + widthsPx[3] * 0.5f, y0, x0 + widthsPx[3] * 0.5f, y1, 1f, 0f);
        }
    }

    private boolean sideVis(int i) {
        return widthsPx[i] > 0f && styles[i] != NvTables.Values.BorderStyle.NONE && (colorsArgb[i] >>> 24) != 0;
    }

    private void drawInsetStroke(Canvas canvas, Rect b, float inset) {
        final float sw = b.width() - 2f * inset, sh = b.height() - 2f * inset;
        if (!(sw > 0f) || !(sh > 0f)) return;
        final float r = Math.max(0f, radiusPx - inset);
        if (continuous && r > 0f) {
            NvBoxViews.buildRRectPath(path, rect, b.left + inset, b.top + inset, sw, sh, r, true);
            canvas.drawPath(path, strokePaint);
        } else {
            rect.set(b.left + inset, b.top + inset, b.right - inset, b.bottom - inset);
            if (r > 0f) canvas.drawRoundRect(rect, r, r, strokePaint);
            else canvas.drawRect(rect, strokePaint);
        }
    }

    private void fillTrap(Canvas c, int i, float ax, float ay, float bx, float by, float cx, float cy, float dx, float dy) {
        if (!sideVis(i)) return;
        path.reset();
        path.moveTo(ax, ay); path.lineTo(bx, by); path.lineTo(cx, cy); path.lineTo(dx, dy); path.close();
        fillPaint.setColor(colorsArgb[i]);
        c.drawPath(path, fillPaint);
    }

    private void strokeEdge(Canvas c, int i, float ax, float ay, float bx, float by, float nx, float ny) {
        if (!sideVis(i)) return;
        final float w = widthsPx[i];
        if (styles[i] == NvTables.Values.BorderStyle.DOUBLE && w >= 3f) {
            final float band = Math.max(1f, (float) Math.floor(w / 3f));
            final float off = (w - band) * 0.5f;
            strokePaint.setPathEffect(null);
            strokePaint.setColor(colorsArgb[i]);
            strokePaint.setStrokeWidth(band);
            c.drawLine(ax - nx * off, ay - ny * off, bx - nx * off, by - ny * off, strokePaint);
            c.drawLine(ax + nx * off, ay + ny * off, bx + nx * off, by + ny * off, strokePaint);
            return;
        }
        configureStroke(styles[i], w, colorsArgb[i]);
        c.drawLine(ax, ay, bx, by, strokePaint);
    }

    @Override public void setAlpha(int alpha) { bgPainter.setAlpha(alpha); fillPaint.setAlpha(alpha); strokePaint.setAlpha(alpha); }
    @Override public void setColorFilter(ColorFilter cf) { bgPainter.setColorFilter(cf); fillPaint.setColorFilter(cf); strokePaint.setColorFilter(cf); }
    @SuppressWarnings("deprecation")
    @Override public int getOpacity() { return PixelFormat.TRANSLUCENT; }
}
