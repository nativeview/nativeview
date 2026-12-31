package io.github.nativeview.android.internal;

import android.graphics.Canvas;
import android.graphics.ColorFilter;
import android.graphics.DashPathEffect;
import android.graphics.Paint;
import android.graphics.Path;
import android.graphics.PathMeasure;
import android.graphics.RectF;

import io.github.nativeview.host.BoxBorders;
import io.github.nativeview.host.ClipGeometry;
import io.github.nativeview.host.Rgba;
import io.github.nativeview.host.generated.NvRuntimeAbi;
import io.github.nativeview.host.generated.NvTables;

import java.util.Objects;

/**
 * Paints the resolved accent edge stripe and borders of one box: uniform or per side, flat-clipped
 * isolated sides or curved mitered rings, solid, dashed, dotted, or double.
 */
final class NvBorderPainter {
    private static final int SOLID = NvTables.Values.BorderStyle.SOLID;
    private static final int NONE = NvTables.Values.BorderStyle.NONE;
    private static final int DASHED = NvTables.Values.BorderStyle.DASHED;
    private static final int DOTTED = NvTables.Values.BorderStyle.DOTTED;
    private static final int DOUBLE = NvTables.Values.BorderStyle.DOUBLE;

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
            final boolean dashed = style == DASHED || style == DOTTED;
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
        return style == DOUBLE && widthPx >= BoxBorders.DOUBLE_BORDER_MIN_WIDTH * density;
    }

    private final Stroke stroke = new Stroke();
    private final Dash[] sideDashes = {new Dash(), new Dash(), new Dash(), new Dash()};
    private final Paint fillPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final PathMeasure pathMeasure = new PathMeasure();
    private final RectF boundsRect = new RectF();
    private final float[] basePts = new float[8];
    private final float[] cornerPts = new float[8];
    private final float[] outerPts = new float[8];
    private final float[] innerPts = new float[8];
    private final NvBoxContour first = new NvBoxContour();
    private final NvBoxContour second = new NvBoxContour();
    private final NvBoxContour inner = new NvBoxContour();
    private final NvBoxContour stripeContour = new NvBoxContour();
    private Path bandPath;
    private Path wedgePath;
    private int alpha = 255;

    /** Physical top, right, bottom, left; a transparent border takes its space, too. */
    final float[] widths = new float[4];
    private final int[] colors = new int[4];
    private final int[] styles = new int[4];
    private final boolean[] present = new boolean[4];
    private final boolean[] flatClipped = new boolean[4];
    private final boolean[] painted = new boolean[4];
    private BoxBorders.DashPattern dashPattern;
    private float density = 1f;
    private boolean uniform = true;
    private boolean visible;
    private boolean hasAnyFlatClipped;
    private boolean stripeVisible;
    private int stripeSide;
    private float stripeWidthPx;
    private int stripeArgb;

    /** Takes the resolved borders (dp); {@code true} when the paint changed. */
    boolean update(BoxBorders.Resolved borders, float nextDensity) {
        final boolean nextUniform = borders.isUniformBorder();
        final boolean nextHasFlat = borders.hasAnyFlatClippedSide();
        final boolean nextStripeVis = borders.hasVisibleStripe();
        final int nextStripeSide = nextStripeVis ? borders.stripeSide : 0;
        final float nextStripePx = nextStripeVis ? NvBoxPainter.borderPx(borders.stripeWidth, nextDensity) : 0f;
        final int nextStripeArgb = nextStripeVis ? Rgba.toArgb(borders.stripeColor) : 0;
        boolean changed = density != nextDensity
                || uniform != nextUniform
                || hasAnyFlatClipped != nextHasFlat
                || stripeVisible != nextStripeVis
                || stripeSide != nextStripeSide
                || stripeWidthPx != nextStripePx
                || stripeArgb != nextStripeArgb
                || !Objects.equals(dashPattern, borders.dash);
        density = nextDensity;
        uniform = nextUniform;
        hasAnyFlatClipped = nextHasFlat;
        stripeVisible = nextStripeVis;
        stripeSide = nextStripeSide;
        stripeWidthPx = nextStripePx;
        stripeArgb = nextStripeArgb;
        dashPattern = borders.dash;
        for (int i = 0; i < 4; i++) {
            final float px = NvBoxPainter.borderPx(borders.widths[i], nextDensity);
            final int argb = Rgba.toArgb(borders.colors[i]);
            final int style = borders.styles[i];
            final boolean pres = borders.sidePresent(i);
            final boolean flat = borders.isFlatClippedSide(i);
            changed |= widths[i] != px || colors[i] != argb || styles[i] != style
                    || present[i] != pres || flatClipped[i] != flat;
            widths[i] = px;
            colors[i] = argb;
            styles[i] = style;
            present[i] = pres;
            flatClipped[i] = flat;
        }
        visible = borders.hasVisibleBorder();
        return changed;
    }

    boolean isVisible() { return visible || stripeVisible; }

    /** Effective uniform border width (px) for inset shadows: minimum side width ({@code 0} when any side is NONE/0). */
    float evenWidth() {
        float m = Float.POSITIVE_INFINITY;
        for (int i = 0; i < 4; i++) {
            final float w = styles[i] == NONE ? 0f : widths[i];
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

    /** Paints accent edge stripe (if any) and borders inside {@code (x, y, w, h)} whose outline is {@code outer}. */
    void paint(Canvas canvas, NvBoxOutline outline, NvBoxContour outer, float x, float y, float w, float h) {
        if (!visible && !stripeVisible) return;
        if (stripeVisible) paintStripe(canvas, outline, outer, x, y, w, h);
        if (!visible) return;
        if (!uniform) {
            if (!outline.isCurved()) paintRectSides(canvas, x, y, x + w, y + h);
            else paintCurvedSides(canvas, outline, outer, x, y, w, h);
            return;
        }
        paintContourStyled(canvas, outline, outer, x, y, w, h, styles[0], widths[0], colors[0], stroke.dash);
    }

    private void paintContourStyled(
            Canvas canvas, NvBoxOutline outline, NvBoxContour outer, float x, float y, float w, float h,
            int style, float width, int argb, Dash dash) {
        final float band = width / 3f;
        final boolean needsEvenPerim = dashPattern != null && dashPattern.align == NvRuntimeAbi.DASH_ALIGN_EVEN
                && (style == DASHED || style == DOTTED);
        if (outline.isShape()) {
            // A stroke along a concave shape's inset path would overlap itself: stroke the edge twice
            // as wide and keep the inner half.
            if (isDouble(style, width, density)) {
                strokeInside(canvas, outer, SOLID, band, argb, 0f, dash);
                if (second.resolve(outline, x, y, w, h, width - band)) {
                    strokeInside(canvas, second, SOLID, band, argb, 0f, dash);
                }
            } else if ((style == DASHED || style == DOTTED) && first.resolve(outline, x, y, w, h, width * 0.5f)) {
                final float perim = needsEvenPerim ? measurePath(first.path()) : 0f;
                first.draw(canvas, stroke.set(dash, style, width, width, argb, Paint.Join.ROUND, density, perim, dashPattern));
            } else {
                final float perim = needsEvenPerim ? measurePath(outer.path()) : 0f;
                strokeInside(canvas, outer, style, width, argb, perim, dash);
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
            first.draw(canvas, stroke.set(dash, style, width, width, argb, Paint.Join.MITER, density, perim, dashPattern));
        } else {
            // The borders meet: they cover the box.
            fillPaint.setColor(scale(argb, alpha));
            outer.draw(canvas, fillPaint);
        }
    }

    /**
     * Paints the layout-neutral accent {@code EdgeStripe} flush inside the padding-box contour
     * (inset by active border widths, or outer contour when borderless), layered below borders.
     */
    private void paintStripe(Canvas canvas, NvBoxOutline outline, NvBoxContour outer, float x, float y, float w, float h) {
        final float bt = present[0] ? widths[0] : 0f;
        final float br = present[1] ? widths[1] : 0f;
        final float bb = present[2] ? widths[2] : 0f;
        final float bl = present[3] ? widths[3] : 0f;
        final boolean hasInset = bt > 0f || br > 0f || bb > 0f || bl > 0f;
        final boolean uniformInset = bt == br && bt == bb && bt == bl;
        final int saved = canvas.save();
        try {
            if (outline.isShape()) {
                if (!hasInset) {
                    outer.clip(canvas);
                    outer.path().computeBounds(boundsRect, true);
                } else if (uniformInset) {
                    if (!stripeContour.resolve(outline, x, y, w, h, bt)) return;
                    stripeContour.clip(canvas);
                    stripeContour.path().computeBounds(boundsRect, true);
                } else {
                    final float minB = Math.min(Math.min(bt, br), Math.min(bb, bl));
                    if (minB > 0f) {
                        if (!stripeContour.resolve(outline, x, y, w, h, minB)) return;
                        stripeContour.clip(canvas);
                    } else {
                        outer.clip(canvas);
                    }
                    outer.path().computeBounds(boundsRect, true);
                    boundsRect.set(
                            boundsRect.left + bl, boundsRect.top + bt,
                            boundsRect.right - br, boundsRect.bottom - bb);
                    if (!(boundsRect.width() > 0f) || !(boundsRect.height() > 0f)) return;
                    canvas.clipRect(boundsRect);
                }
            } else if (!hasInset) {
                if (outline.isCurved()) outer.clip(canvas);
                boundsRect.set(x, y, x + w, y + h);
            } else {
                if (!stripeContour.resolve(outline, x, y, w, h, bt, br, bb, bl)) return;
                if (outline.continuous && !uniformInset) outer.clip(canvas);
                stripeContour.clip(canvas);
                boundsRect.set(stripeContour.rect());
            }
            final float pw = boundsRect.width(), ph = boundsRect.height();
            if (!(pw > 0f) || !(ph > 0f)) return;
            final float sx0 = boundsRect.left, sy0 = boundsRect.top;
            final float sx1 = boundsRect.right, sy1 = boundsRect.bottom;
            fillPaint.setColor(scale(stripeArgb, alpha));
            switch (stripeSide) {
                case 0: canvas.drawRect(sx0, sy0, sx1, sy0 + Math.min(stripeWidthPx, ph), fillPaint); break;
                case 1: canvas.drawRect(sx1 - Math.min(stripeWidthPx, pw), sy0, sx1, sy1, fillPaint); break;
                case 2: canvas.drawRect(sx0, sy1 - Math.min(stripeWidthPx, ph), sx1, sy1, fillPaint); break;
                default: canvas.drawRect(sx0, sy0, sx0 + Math.min(stripeWidthPx, pw), sy1, fillPaint); break;
            }
        } finally {
            canvas.restoreToCount(saved);
        }
    }

    private void paintCurvedSides(
            Canvas canvas, NvBoxOutline outline, NvBoxContour outer, float x, float y, float w, float h) {
        if (outline.isShape()) {
            outer.path().computeBounds(boundsRect, true);
            if (!(boundsRect.width() > 0f) || !(boundsRect.height() > 0f)) return;
        } else {
            boundsRect.set(x, y, x + w, y + h);
        }
        final float bx0 = boundsRect.left, by0 = boundsRect.top;
        final float bx1 = boundsRect.right, by1 = boundsRect.bottom;
        final float bw = bx1 - bx0, bh = by1 - by0;

        if (hasAnyFlatClipped) {
            final float fwt = flatClipped[0] ? widths[0] : 0f, fwr = flatClipped[1] ? widths[1] : 0f;
            final float fwb = flatClipped[2] ? widths[2] : 0f, fwl = flatClipped[3] ? widths[3] : 0f;
            final float fsx = fwl + fwr > bw && fwl + fwr > 0f ? bw / (fwl + fwr) : 1f;
            final float fsy = fwt + fwb > bh && fwt + fwb > 0f ? bh / (fwt + fwb) : 1f;
            final int saved = canvas.save();
            outer.clip(canvas);
            if (flatClipped[0]) {
                fillPaint.setColor(scale(colors[0], alpha));
                canvas.drawRect(bx0, by0, bx1, by0 + fwt * fsy, fillPaint);
            }
            if (flatClipped[1]) {
                fillPaint.setColor(scale(colors[1], alpha));
                canvas.drawRect(bx1 - fwr * fsx, by0, bx1, by1, fillPaint);
            }
            if (flatClipped[2]) {
                fillPaint.setColor(scale(colors[2], alpha));
                canvas.drawRect(bx0, by1 - fwb * fsy, bx1, by1, fillPaint);
            }
            if (flatClipped[3]) {
                fillPaint.setColor(scale(colors[3], alpha));
                canvas.drawRect(bx0, by0, bx0 + fwl * fsx, by1, fillPaint);
            }
            canvas.restoreToCount(saved);
        }

        boolean hasCurved = false;
        boolean hasCurvedSolid = false;
        for (int i = 0; i < 4; i++) {
            if (shows(i) && !flatClipped[i]) {
                hasCurved = true;
                if (isCurvedSolid(i)) hasCurvedSolid = true;
            }
        }
        if (!hasCurved) return;

        final float wt = present[0] ? widths[0] : 0f;
        final float wr = present[1] ? widths[1] : 0f;
        final float wb = present[2] ? widths[2] : 0f;
        final float wl = present[3] ? widths[3] : 0f;
        final float halfMin = 0.5f * Math.min(bw, bh);
        final float cornerExt;
        if (outline.isShape()) {
            cornerExt = halfMin;
        } else if (outline.continuous) {
            cornerExt = Math.min(outline.radiusPx * ClipGeometry.CONTINUOUS_EXTENSION, halfMin);
        } else {
            cornerExt = Math.min(outline.radiusPx, halfMin);
        }
        computeWedgeGeometry(bx0, by0, bx1, by1, wt, wr, wb, wl, cornerExt);

        if (hasCurvedSolid) {
            paintCurvedSolidSides(canvas, outline, outer, x, y, w, h, wt, wr, wb, wl);
        }
        paintCurvedStyledSides(canvas, outline, outer, x, y, w, h);
    }

    private void paintCurvedSolidSides(
            Canvas canvas, NvBoxOutline outline, NvBoxContour outer,
            float x, float y, float w, float h, float wt, float wr, float wb, float wl) {
        final boolean isShape = outline.isShape();
        Path sharedRing = null;
        if (!isShape) {
            sharedRing = buildEvenOddRing(outer, outline, x, y, w, h, wt, wr, wb, wl);
        }
        painted[0] = painted[1] = painted[2] = painted[3] = false;
        for (int s = 0; s < 4; s++) {
            if (painted[s] || !isCurvedSolid(s)) continue;
            int start = s;
            while (!painted[(start + 3) & 3] && matchesSolidRun(start, (start + 3) & 3, isShape)) {
                start = (start + 3) & 3;
                if (start == s) break;
            }
            int count = 0;
            int cur = start;
            while (count < 4 && !painted[cur] && matchesSolidRun(start, cur, isShape)) {
                painted[cur] = true;
                count++;
                cur = (cur + 1) & 3;
            }
            final Path ring = isShape
                    ? buildEvenOddRing(outer, outline, x, y, w, h, widths[start], widths[start], widths[start], widths[start])
                    : sharedRing;
            final int saved = canvas.save();
            if (isShape || outline.continuous) outer.clip(canvas);
            if (count < 4) canvas.clipPath(buildWedgeRun(start, count));
            fillPaint.setColor(scale(colors[start], alpha));
            canvas.drawPath(ring, fillPaint);
            canvas.restoreToCount(saved);
        }
    }

    private void paintCurvedStyledSides(
            Canvas canvas, NvBoxOutline outline, NvBoxContour outer, float x, float y, float w, float h) {
        for (int i = 0; i < 4; i++) {
            if (!shows(i) || flatClipped[i] || isCurvedSolid(i)) continue;
            final int saved = canvas.save();
            canvas.clipPath(buildWedgeRun(i, 1));
            paintContourStyled(canvas, outline, outer, x, y, w, h, styles[i], widths[i], colors[i], sideDashes[i]);
            canvas.restoreToCount(saved);
        }
    }

    private Path buildEvenOddRing(
            NvBoxContour outer, NvBoxOutline outline, float x, float y, float w, float h,
            float wt, float wr, float wb, float wl) {
        if (bandPath == null) bandPath = new Path();
        bandPath.rewind();
        bandPath.setFillType(Path.FillType.EVEN_ODD);
        bandPath.addPath(outer.path());
        if (inner.resolve(outline, x, y, w, h, wt, wr, wb, wl)) {
            bandPath.addPath(inner.path());
        }
        return bandPath;
    }

    private boolean isCurvedSolid(int side) {
        if (!shows(side) || flatClipped[side]) return false;
        final int st = styles[side];
        return st == SOLID || (st == DOUBLE && !isDouble(st, widths[side], density));
    }

    private boolean matchesSolidRun(int ref, int cand, boolean isShape) {
        return isCurvedSolid(cand) && colors[cand] == colors[ref] && (!isShape || widths[cand] == widths[ref]);
    }

    private void computeWedgeGeometry(
            float x0, float y0, float x1, float y1,
            float wt, float wr, float wb, float wl, float cornerExt) {
        final float bw = x1 - x0, bh = y1 - y0;
        final float sx = wl + wr > bw && wl + wr > 0f ? bw / (wl + wr) : 1f;
        final float sy = wt + wb > bh && wt + wb > 0f ? bh / (wt + wb) : 1f;
        setCorner(0, wl * sx, wt * sy, bw, bh, cornerExt);
        setCorner(1, wr * sx, wt * sy, bw, bh, cornerExt);
        setCorner(2, wr * sx, wb * sy, bw, bh, cornerExt);
        setCorner(3, wl * sx, wb * sy, bw, bh, cornerExt);
        clampEdge(0, 1, 0, bw);
        clampEdge(3, 2, 0, bw);
        clampEdge(0, 3, 1, bh);
        clampEdge(1, 2, 1, bh);
        outerPts[0] = x0; outerPts[1] = y0;
        outerPts[2] = x1; outerPts[3] = y0;
        outerPts[4] = x1; outerPts[5] = y1;
        outerPts[6] = x0; outerPts[7] = y1;
        innerPts[0] = x0 + cornerPts[0]; innerPts[1] = y0 + cornerPts[1];
        innerPts[2] = x1 - cornerPts[2]; innerPts[3] = y0 + cornerPts[3];
        innerPts[4] = x1 - cornerPts[4]; innerPts[5] = y1 - cornerPts[5];
        innerPts[6] = x0 + cornerPts[6]; innerPts[7] = y1 - cornerPts[7];
    }

    private void setCorner(int idx, float dx, float dy, float bw, float bh, float cornerExt) {
        final int o = idx * 2;
        basePts[o] = dx;
        basePts[o + 1] = dy;
        if (cornerExt <= 0f || (dx == 0f && dy == 0f)) {
            cornerPts[o] = dx;
            cornerPts[o + 1] = dy;
        } else if (dx == 0f) {
            cornerPts[o] = 0f;
            cornerPts[o + 1] = Math.min(bh, Math.max(dy, cornerExt));
        } else if (dy == 0f) {
            cornerPts[o] = Math.min(bw, Math.max(dx, cornerExt));
            cornerPts[o + 1] = 0f;
        } else {
            final float maxD = Math.max(dx, dy);
            final float scale = maxD < cornerExt ? cornerExt / maxD : 1f;
            cornerPts[o] = dx * scale;
            cornerPts[o + 1] = dy * scale;
        }
    }

    private void clampEdge(int a, int b, int axis, float span) {
        final int ai = a * 2 + axis, bi = b * 2 + axis;
        final float sum = cornerPts[ai] + cornerPts[bi];
        if (sum <= span) return;
        final float ba = basePts[ai], bb = basePts[bi];
        final float extraSum = (cornerPts[ai] - ba) + (cornerPts[bi] - bb);
        if (extraSum <= 0f) return;
        final float f = Math.max(0f, (span - ba - bb) / extraSum);
        cornerPts[a * 2] = basePts[a * 2] + (cornerPts[a * 2] - basePts[a * 2]) * f;
        cornerPts[a * 2 + 1] = basePts[a * 2 + 1] + (cornerPts[a * 2 + 1] - basePts[a * 2 + 1]) * f;
        cornerPts[b * 2] = basePts[b * 2] + (cornerPts[b * 2] - basePts[b * 2]) * f;
        cornerPts[b * 2 + 1] = basePts[b * 2 + 1] + (cornerPts[b * 2 + 1] - basePts[b * 2 + 1]) * f;
    }

    private Path buildWedgeRun(int start, int count) {
        if (wedgePath == null) wedgePath = new Path();
        wedgePath.rewind();
        wedgePath.setFillType(Path.FillType.WINDING);
        final int s0 = start & 3;
        wedgePath.moveTo(outerPts[s0 * 2], outerPts[s0 * 2 + 1]);
        for (int step = 1; step <= count; step++) {
            final int idx = (start + step) & 3;
            wedgePath.lineTo(outerPts[idx * 2], outerPts[idx * 2 + 1]);
        }
        for (int step = count; step >= 0; step--) {
            final int idx = (start + step) & 3;
            wedgePath.lineTo(innerPts[idx * 2], innerPts[idx * 2 + 1]);
        }
        wedgePath.close();
        return wedgePath;
    }

    private float measurePath(Path path) {
        pathMeasure.setPath(path, false);
        float total = 0f;
        do {
            total += pathMeasure.getLength();
        } while (pathMeasure.nextContour());
        return total;
    }

    private void strokeInside(
            Canvas canvas, NvBoxContour contour, int style, float width, int argb, float perim, Dash dash) {
        final int saved = canvas.save();
        contour.clip(canvas);
        contour.draw(canvas, stroke.set(dash, style, width * 2f, width, argb, Paint.Join.ROUND, density, perim, dashPattern));
        canvas.restoreToCount(saved);
    }

    private boolean shows(int side) {
        return widths[side] > 0f && styles[side] != NONE && (colors[side] >>> 24) != 0;
    }

    private void paintRectSides(Canvas canvas, float x0, float y0, float x1, float y1) {
        boolean solid = true;
        for (int i = 0; i < 4; i++) solid &= !shows(i) || styles[i] == SOLID;
        if (solid) {
            final float bw = x1 - x0, bh = y1 - y0;
            final float wt = present[0] ? widths[0] : 0f, wr = present[1] ? widths[1] : 0f;
            final float wb = present[2] ? widths[2] : 0f, wl = present[3] ? widths[3] : 0f;
            final float sx = wl + wr > bw && wl + wr > 0f ? bw / (wl + wr) : 1f;
            final float sy = wt + wb > bh && wt + wb > 0f ? bh / (wt + wb) : 1f;
            final float t = y0 + wt * sy, r = x1 - wr * sx, b = y1 - wb * sy, l = x0 + wl * sx;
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
        if (wedgePath == null) wedgePath = new Path();
        wedgePath.rewind();
        wedgePath.setFillType(Path.FillType.WINDING);
        wedgePath.moveTo(ax, ay);
        wedgePath.lineTo(bx, by);
        wedgePath.lineTo(cx, cy);
        wedgePath.lineTo(dx, dy);
        wedgePath.close();
        fillPaint.setColor(scale(colors[side], alpha));
        canvas.drawPath(wedgePath, fillPaint);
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
