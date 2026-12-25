package io.github.nativeview.android.internal;

import android.graphics.Canvas;
import android.graphics.ColorFilter;
import android.graphics.DashPathEffect;
import android.graphics.Paint;
import android.graphics.Path;

import io.github.nativeview.host.BoxBorders;
import io.github.nativeview.host.Rgba;
import io.github.nativeview.host.generated.NvTables;

/** Paints the resolved borders of one box: uniform or per side, solid, dashed, dotted, or double. */
final class NvBorderPainter {
    private static final int SOLID = NvTables.Values.BorderStyle.SOLID;

    /** The dash pattern of one line, kept so that steady frames create no {@link DashPathEffect}. */
    private static final class Dash {
        private int style = -1;
        private float px;
        private DashPathEffect effect;

        DashPathEffect of(int nextStyle, float nextPx) {
            if (style != nextStyle || px != nextPx) {
                effect = new DashPathEffect(BoxBorders.dashPattern(nextStyle, nextPx), 0f);
                style = nextStyle;
                px = nextPx;
            }
            return effect;
        }
    }

    /** Stroke settings; {@link #set} allocates nothing while style and width stay. */
    static final class Stroke {
        final Paint paint = new Paint(Paint.ANTI_ALIAS_FLAG);
        private int alpha = 255;
        private final Dash dash = new Dash();

        Stroke() { paint.setStyle(Paint.Style.STROKE); }

        void setAlpha(int next) { alpha = Math.max(0, Math.min(255, next)); }

        /** Prepares a {@code widthPx} stroke whose dashes are cut for a {@code dashFor} px border. */
        Paint set(int style, float widthPx, float dashFor, int argb, Paint.Join join) {
            return set(dash, style, widthPx, dashFor, argb, join);
        }

        private Paint set(Dash dash, int style, float widthPx, float dashFor, int argb, Paint.Join join) {
            paint.setColor(scale(argb, alpha));
            paint.setStrokeWidth(widthPx);
            paint.setStrokeJoin(join);
            paint.setStrokeCap(style == NvTables.Values.BorderStyle.DOTTED ? Paint.Cap.ROUND : Paint.Cap.BUTT);
            final boolean dashed = style == NvTables.Values.BorderStyle.DASHED || style == NvTables.Values.BorderStyle.DOTTED;
            paint.setPathEffect(dashed ? dash.of(style, dashFor) : null);
            return paint;
        }
    }

    static int scale(int argb, int alpha) {
        return alpha == 255 ? argb : ((argb >>> 24) * alpha / 255) << 24 | (argb & 0xFFFFFF);
    }

    static boolean isDouble(int style, float widthPx, float density) {
        return style == NvTables.Values.BorderStyle.DOUBLE && widthPx >= BoxBorders.DOUBLE_BORDER_MIN_WIDTH * density;
    }

    private final Stroke stroke = new Stroke();
    private final Dash[] sideDashes = {new Dash(), new Dash(), new Dash(), new Dash()};
    private final Paint fillPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private Path trapezoid;
    private final NvBoxContour first = new NvBoxContour();
    private final NvBoxContour second = new NvBoxContour();
    private int alpha = 255;

    /** Physical top, right, bottom, left; a transparent border takes its space, too. */
    final float[] widths = new float[4];
    private final int[] colors = new int[4];
    private final int[] styles = new int[4];
    private float density = 1f;
    private boolean uniform = true;
    private boolean visible;

    /** Takes the resolved borders (dp); {@code true} when the paint changed. */
    boolean update(BoxBorders.Resolved borders, float nextDensity) {
        final boolean nextUniform = borders.isUniformBorder();
        boolean changed = density != nextDensity || uniform != nextUniform;
        density = nextDensity;
        uniform = nextUniform;
        for (int i = 0; i < 4; i++) {
            final float px = NvBoxPainter.borderPx(borders.widths[i], nextDensity);
            final int argb = Rgba.toArgb(borders.colors[i]);
            final int style = borders.styles[i];
            changed |= widths[i] != px || colors[i] != argb || styles[i] != style;
            widths[i] = px;
            colors[i] = argb;
            styles[i] = style;
        }
        visible = borders.hasVisibleBorder();
        return changed;
    }

    boolean isVisible() { return visible; }

    /** The border width that insets shadows, {@code 0} when the sides differ. */
    float evenWidth() { return uniform ? widths[0] : 0f; }

    void setAlpha(int next) {
        alpha = Math.max(0, Math.min(255, next));
        stroke.setAlpha(next);
    }

    void setColorFilter(ColorFilter filter) {
        stroke.paint.setColorFilter(filter);
        fillPaint.setColorFilter(filter);
    }

    /** Paints inside the box at {@code (x, y, w, h)} whose resolved outline is {@code outer}. */
    void paint(Canvas canvas, NvBoxOutline outline, NvBoxContour outer, float x, float y, float w, float h) {
        if (!visible) return;
        if (!uniform) {
            final int saved = canvas.save();
            if (outline.isCurved()) outer.clip(canvas);
            paintSides(canvas, x, y, x + w, y + h);
            canvas.restoreToCount(saved);
            return;
        }
        final float width = widths[0];
        final int argb = colors[0];
        final int style = styles[0];
        final float band = width / 3f;
        if (outline.isShape()) {
            // A stroke along a concave shape's inset path would overlap itself: stroke the edge twice
            // as wide and keep the inner half.
            if (isDouble(style, width, density)) {
                strokeInside(canvas, outer, SOLID, band, argb);
                if (second.resolve(outline, x, y, w, h, width - band)) strokeInside(canvas, second, SOLID, band, argb);
            } else if ((style == NvTables.Values.BorderStyle.DASHED || style == NvTables.Values.BorderStyle.DOTTED)
                    && first.resolve(outline, x, y, w, h, width * 0.5f)) {
                first.draw(canvas, stroke.set(style, width, width, argb, Paint.Join.ROUND));
            } else {
                strokeInside(canvas, outer, style, width, argb);
            }
        } else if (isDouble(style, width, density)) {
            final Paint paint = stroke.set(SOLID, band, band, argb, Paint.Join.MITER);
            if (first.resolve(outline, x, y, w, h, band * 0.5f)) first.draw(canvas, paint);
            if (second.resolve(outline, x, y, w, h, width - band * 0.5f)) second.draw(canvas, paint);
        } else if (first.resolve(outline, x, y, w, h, width * 0.5f)) {
            first.draw(canvas, stroke.set(style, width, width, argb, Paint.Join.MITER));
        } else {
            // The borders meet: they cover the box.
            fillPaint.setColor(scale(argb, alpha));
            outer.draw(canvas, fillPaint);
        }
    }

    private void strokeInside(Canvas canvas, NvBoxContour contour, int style, float width, int argb) {
        final int saved = canvas.save();
        contour.clip(canvas);
        contour.draw(canvas, stroke.set(style, width * 2f, width, argb, Paint.Join.ROUND));
        canvas.restoreToCount(saved);
    }

    private boolean shows(int side) {
        return widths[side] > 0f && styles[side] != NvTables.Values.BorderStyle.NONE && (colors[side] >>> 24) != 0;
    }

    private float shown(int side) { return shows(side) ? widths[side] : 0f; }

    private void paintSides(Canvas canvas, float x0, float y0, float x1, float y1) {
        boolean solid = true;
        for (int i = 0; i < 4; i++) solid &= !shows(i) || styles[i] == SOLID;
        if (solid) {
            // Mitered corners: neighbors meet on the diagonal.
            final float t = y0 + shown(0), r = x1 - shown(1), b = y1 - shown(2), l = x0 + shown(3);
            fillSide(canvas, 0, x0, y0, x1, y0, r, t, l, t);
            fillSide(canvas, 1, x1, y0, x1, y1, r, b, r, t);
            fillSide(canvas, 2, x1, y1, x0, y1, l, b, r, b);
            fillSide(canvas, 3, x0, y1, x0, y0, l, t, l, b);
            return;
        }
        final float t = y0 + widths[0] * 0.5f, r = x1 - widths[1] * 0.5f;
        final float b = y1 - widths[2] * 0.5f, l = x0 + widths[3] * 0.5f;
        strokeSide(canvas, 0, x0, t, x1, t);
        strokeSide(canvas, 1, r, y0, r, y1);
        strokeSide(canvas, 2, x0, b, x1, b);
        strokeSide(canvas, 3, l, y0, l, y1);
    }

    private void fillSide(
            Canvas canvas, int side, float ax, float ay, float bx, float by, float cx, float cy, float dx, float dy) {
        if (!shows(side)) return;
        if (trapezoid == null) trapezoid = new Path();
        trapezoid.rewind();
        trapezoid.moveTo(ax, ay);
        trapezoid.lineTo(bx, by);
        trapezoid.lineTo(cx, cy);
        trapezoid.lineTo(dx, dy);
        trapezoid.close();
        fillPaint.setColor(scale(colors[side], alpha));
        canvas.drawPath(trapezoid, fillPaint);
    }

    private void strokeSide(Canvas canvas, int side, float ax, float ay, float bx, float by) {
        if (!shows(side)) return;
        final float width = widths[side];
        if (!isDouble(styles[side], width, density)) {
            canvas.drawLine(ax, ay, bx, by, stroke.set(sideDashes[side], styles[side], width, width, colors[side], Paint.Join.MITER));
            return;
        }
        final float band = width / 3f;
        final float dx = ax == bx ? band : 0f, dy = ax == bx ? 0f : band;
        final Paint paint = stroke.set(SOLID, band, band, colors[side], Paint.Join.MITER);
        canvas.drawLine(ax - dx, ay - dy, bx - dx, by - dy, paint);
        canvas.drawLine(ax + dx, ay + dy, bx + dx, by + dy, paint);
    }
}
