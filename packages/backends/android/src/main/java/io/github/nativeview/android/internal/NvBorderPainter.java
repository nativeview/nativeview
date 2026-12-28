package io.github.nativeview.android.internal;

import android.graphics.Canvas;
import android.graphics.ColorFilter;
import android.graphics.DashPathEffect;
import android.graphics.Paint;
import android.graphics.Path;
import android.graphics.PathMeasure;

import io.github.nativeview.host.BoxBorders;
import io.github.nativeview.host.Rgba;
import io.github.nativeview.host.generated.NvRuntimeAbi;
import io.github.nativeview.host.generated.NvTables;

import java.util.Objects;

/** Paints the resolved borders of one box: uniform or per side, solid, dashed, dotted, or double. */
final class NvBorderPainter {
    private static final int SOLID = NvTables.Values.BorderStyle.SOLID;

    /** The dash pattern of one line, kept so that steady frames create no {@link DashPathEffect}. */
    private static final class Dash {
        private int style = -1;
        private float px = Float.NaN, density = Float.NaN, perimeterPx = Float.NaN;
        private BoxBorders.DashPattern pattern;
        private DashPathEffect effect;
        private Paint.Cap cap = Paint.Cap.BUTT;

        void resolve(int nextStyle, float nextPx, float nextDensity, float nextPerimPx, BoxBorders.DashPattern nextPattern) {
            final float d = Float.isFinite(nextDensity) && nextDensity > 0f ? nextDensity : 1f;
            final boolean needsPerim = nextPattern != null && nextPattern.align == NvRuntimeAbi.DASH_ALIGN_EVEN;
            final float p = needsPerim ? nextPerimPx : 0f;
            if (style == nextStyle
                    && Float.floatToRawIntBits(px) == Float.floatToRawIntBits(nextPx)
                    && Float.floatToRawIntBits(density) == Float.floatToRawIntBits(d)
                    && Float.floatToRawIntBits(perimeterPx) == Float.floatToRawIntBits(p)
                    && Objects.equals(pattern, nextPattern)) {
                return;
            }
            style = nextStyle;
            px = nextPx;
            density = d;
            perimeterPx = p;
            pattern = nextPattern;
            final BoxBorders.ResolvedDash rd = BoxBorders.resolveDashPattern(nextStyle, nextPx / d, p / d, nextPattern);
            if (rd == null) {
                effect = null;
                cap = Paint.Cap.BUTT;
                return;
            }
            cap = toAndroidCap(rd.cap);
            float onPx = rd.on * d;
            float offPx = rd.off * d;
            if (rd.cap != NvRuntimeAbi.STROKE_CAP_BUTT && onPx < 0.01f) {
                final float eps = Math.min(0.01f, offPx * 0.5f);
                offPx = (onPx + offPx) - eps;
                onPx = eps;
            }
            effect = new DashPathEffect(new float[]{onPx, offPx}, 0f);
        }

        private static Paint.Cap toAndroidCap(int cap) {
            if (cap == NvRuntimeAbi.STROKE_CAP_ROUND) return Paint.Cap.ROUND;
            if (cap == NvRuntimeAbi.STROKE_CAP_SQUARE) return Paint.Cap.SQUARE;
            return Paint.Cap.BUTT;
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
            return set(dash, style, widthPx, dashFor, argb, join, 1f, 0f, null);
        }

        Paint set(int style, float widthPx, float dashFor, int argb, Paint.Join join,
                float density, float perimeterPx, BoxBorders.DashPattern pattern) {
            return set(dash, style, widthPx, dashFor, argb, join, density, perimeterPx, pattern);
        }

        private Paint set(Dash dash, int style, float widthPx, float dashFor, int argb, Paint.Join join,
                float density, float perimeterPx, BoxBorders.DashPattern pattern) {
            paint.setColor(scale(argb, alpha));
            paint.setStrokeWidth(widthPx);
            paint.setStrokeJoin(join);
            final boolean dashed = style == NvTables.Values.BorderStyle.DASHED || style == NvTables.Values.BorderStyle.DOTTED;
            if (dashed) {
                dash.resolve(style, dashFor, density, perimeterPx, pattern);
                paint.setStrokeCap(dash.cap);
                paint.setPathEffect(dash.effect);
            } else {
                paint.setStrokeCap(Paint.Cap.BUTT);
                paint.setPathEffect(null);
            }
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
    private final PathMeasure pathMeasure = new PathMeasure();
    private Path trapezoid;
    private final NvBoxContour first = new NvBoxContour();
    private final NvBoxContour second = new NvBoxContour();
    private int alpha = 255;

    /** Physical top, right, bottom, left; a transparent border takes its space, too. */
    final float[] widths = new float[4];
    private final int[] colors = new int[4];
    private final int[] styles = new int[4];
    private BoxBorders.DashPattern dashPattern;
    private float density = 1f;
    private boolean uniform = true;
    private boolean visible;

    /** Takes the resolved borders (dp); {@code true} when the paint changed. */
    boolean update(BoxBorders.Resolved borders, float nextDensity) {
        final boolean nextUniform = borders.isUniformBorder();
        boolean changed = density != nextDensity || uniform != nextUniform
                || !Objects.equals(dashPattern, borders.dash);
        density = nextDensity;
        uniform = nextUniform;
        dashPattern = borders.dash;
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

    /** Effective uniform border width (px) for inset shadows: minimum side width ({@code 0} when any side is NONE/0). */
    float evenWidth() {
        float m = Float.POSITIVE_INFINITY;
        for (int i = 0; i < 4; i++) {
            final float w = styles[i] == NvTables.Values.BorderStyle.NONE ? 0f : widths[i];
            if (w < m) m = w;
        }
        return m;
    }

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
        final boolean needsEvenPerim = dashPattern != null && dashPattern.align == NvRuntimeAbi.DASH_ALIGN_EVEN
                && (style == NvTables.Values.BorderStyle.DASHED || style == NvTables.Values.BorderStyle.DOTTED);
        if (outline.isShape()) {
            // A stroke along a concave shape's inset path would overlap itself: stroke the edge twice
            // as wide and keep the inner half.
            if (isDouble(style, width, density)) {
                strokeInside(canvas, outer, SOLID, band, argb, 0f);
                if (second.resolve(outline, x, y, w, h, width - band)) strokeInside(canvas, second, SOLID, band, argb, 0f);
            } else if ((style == NvTables.Values.BorderStyle.DASHED || style == NvTables.Values.BorderStyle.DOTTED)
                    && first.resolve(outline, x, y, w, h, width * 0.5f)) {
                final float perim = needsEvenPerim ? measurePath(first.path()) : 0f;
                first.draw(canvas, stroke.set(style, width, width, argb, Paint.Join.ROUND, density, perim, dashPattern));
            } else {
                final float perim = needsEvenPerim ? measurePath(outer.path()) : 0f;
                strokeInside(canvas, outer, style, width, argb, perim);
            }
        } else if (isDouble(style, width, density)) {
            final Paint paint = stroke.set(SOLID, band, band, argb, Paint.Join.MITER);
            if (first.resolve(outline, x, y, w, h, band * 0.5f)) first.draw(canvas, paint);
            if (second.resolve(outline, x, y, w, h, width - band * 0.5f)) second.draw(canvas, paint);
        } else if (first.resolve(outline, x, y, w, h, width * 0.5f)) {
            float perim = 0f;
            if (needsEvenPerim) {
                final float midR = Math.max(0f, Math.min(outline.radiusPx, 0.5f * Math.min(w, h)) - width * 0.5f);
                perim = BoxBorders.rrectPerimeter(first.rect().width(), first.rect().height(), midR, outline.continuous);
            }
            first.draw(canvas, stroke.set(style, width, width, argb, Paint.Join.MITER, density, perim, dashPattern));
        } else {
            // The borders meet: they cover the box.
            fillPaint.setColor(scale(argb, alpha));
            outer.draw(canvas, fillPaint);
        }
    }

    private float measurePath(Path path) {
        pathMeasure.setPath(path, false);
        float total = 0f;
        do {
            total += pathMeasure.getLength();
        } while (pathMeasure.nextContour());
        return total;
    }

    private void strokeInside(Canvas canvas, NvBoxContour contour, int style, float width, int argb, float perim) {
        final int saved = canvas.save();
        contour.clip(canvas);
        contour.draw(canvas, stroke.set(style, width * 2f, width, argb, Paint.Join.ROUND, density, perim, dashPattern));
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
            final float len = (float) Math.hypot(bx - ax, by - ay);
            canvas.drawLine(ax, ay, bx, by,
                    stroke.set(sideDashes[side], styles[side], width, width, colors[side], Paint.Join.MITER,
                            density, len, dashPattern));
            return;
        }
        final float band = width / 3f;
        final float dx = ax == bx ? band : 0f, dy = ax == bx ? 0f : band;
        final Paint paint = stroke.set(SOLID, band, band, colors[side], Paint.Join.MITER);
        canvas.drawLine(ax - dx, ay - dy, bx - dx, by - dy, paint);
        canvas.drawLine(ax + dx, ay + dy, bx + dx, by + dy, paint);
    }
}
