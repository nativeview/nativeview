package io.github.nativeview.android.internal;

import android.graphics.Canvas;
import android.graphics.ColorFilter;
import android.graphics.Paint;

import io.github.nativeview.host.BoxBorders;
import io.github.nativeview.host.Rgba;
import io.github.nativeview.host.generated.NvTables;

/**
 * Paints a box's focus ring and CSS outline around its {@link NvBoxOutline}, above the content and
 * without layout. Shared by Android Views ({@link NvOutlineDrawable}) and Jetpack Compose.
 */
public final class NvOutlinePainter {
    private static final int SOLID = NvTables.Values.BorderStyle.SOLID;

    private final NvBorderPainter.Stroke stroke = new NvBorderPainter.Stroke();
    // One contour per band, so a ring beside an outline does not resolve again in every frame.
    private final NvBoxContour gapContour = new NvBoxContour();
    private final NvBoxContour ringContour = new NvBoxContour();
    private final NvBoxContour outlineContour = new NvBoxContour();
    private final NvBoxContour secondContour = new NvBoxContour();

    private NvBoxOutline shape = NvBoxOutline.of(null, 0f, false, 1f, null);
    private int outlineArgb, outlineStyle, ringArgb, gapArgb;
    private float outlinePx, offsetPx, ringPx, gapPx;
    private boolean ringInset;

    /** Sets the outline (dp) and the ring of {@code borders}; {@code true} when the paint changed. */
    public boolean update(
            NvBoxOutline nextShape, int outlineRgba, float outlineWidth, float outlineOffset, int style,
            BoxBorders.Resolved borders) {
        final float d = nextShape.density;
        final boolean outlined = style != NvTables.Values.BorderStyle.NONE && Rgba.a(outlineRgba) != 0 && outlineWidth > 0f;
        final boolean ringed = borders.hasVisibleRing();
        final int nextOutlineArgb = outlined ? Rgba.toArgb(outlineRgba) : 0;
        final float nextOutlinePx = outlined ? outlineWidth * d : 0f;
        final float nextOffsetPx = outlined && Float.isFinite(outlineOffset) ? outlineOffset * d : 0f;
        final int nextStyle = outlined ? style : SOLID;
        final int nextRingArgb = ringed ? Rgba.toArgb(borders.ringColor) : 0;
        final float nextRingPx = ringed ? borders.ringWidth * d : 0f;
        final float nextGapPx = ringed ? borders.ringOffsetWidth * d : 0f;
        final int nextGapArgb = ringed ? Rgba.toArgb(borders.ringOffsetColor) : 0;
        final boolean nextInset = ringed && borders.ringInset;
        if (shape.equals(nextShape) && outlineArgb == nextOutlineArgb && outlinePx == nextOutlinePx
                && offsetPx == nextOffsetPx && outlineStyle == nextStyle && ringArgb == nextRingArgb
                && ringPx == nextRingPx && gapPx == nextGapPx && gapArgb == nextGapArgb && ringInset == nextInset) {
            return false;
        }
        if (!shape.equals(nextShape)) shape = nextShape;
        outlineArgb = nextOutlineArgb;
        outlinePx = nextOutlinePx;
        offsetPx = nextOffsetPx;
        outlineStyle = nextStyle;
        ringArgb = nextRingArgb;
        ringPx = nextRingPx;
        gapPx = nextGapPx;
        gapArgb = nextGapArgb;
        ringInset = nextInset;
        return true;
    }

    public boolean isVisible() { return outlinePx > 0f || ringPx > 0f; }

    /** How far the paint reaches outside the box. */
    float extentPx() {
        return Math.max(outlinePx > 0f ? offsetPx + outlinePx : 0f, ringPx > 0f && !ringInset ? gapPx + ringPx : 0f);
    }

    void setAlpha(int alpha) { stroke.setAlpha(alpha); }

    void setColorFilter(ColorFilter filter) { stroke.paint.setColorFilter(filter); }

    /** Paints around the box at {@code (x, y, w, h)} px. */
    public void paint(Canvas canvas, float x, float y, float w, float h) {
        if (ringPx > 0f) {
            if (gapPx > 0f && (gapArgb >>> 24) != 0) {
                band(canvas, gapContour, x, y, w, h, gapArgb, SOLID, gapPx, ringInset ? -gapPx : 0f);
            }
            band(canvas, ringContour, x, y, w, h, ringArgb, SOLID, ringPx, ringInset ? -(gapPx + ringPx) : gapPx);
        }
        if (!(outlinePx > 0f)) return;
        if (NvBorderPainter.isDouble(outlineStyle, outlinePx, shape.density)) {
            final float line = outlinePx / 3f;
            band(canvas, outlineContour, x, y, w, h, outlineArgb, SOLID, line, offsetPx);
            band(canvas, secondContour, x, y, w, h, outlineArgb, SOLID, line, offsetPx + outlinePx - line);
        } else {
            band(canvas, outlineContour, x, y, w, h, outlineArgb, outlineStyle, outlinePx, offsetPx);
        }
    }

    /** Strokes a {@code width} px band whose inner edge lies {@code offset} px outside the box. */
    private void band(
            Canvas canvas, NvBoxContour contour, float x, float y, float w, float h,
            int argb, int style, float width, float offset) {
        if (!contour.resolve(shape, x, y, w, h, -(offset + 0.5f * width))) return;
        contour.draw(canvas, stroke.set(
                style, width, width, argb, shape.isShape() ? Paint.Join.ROUND : Paint.Join.MITER,
                shape.density, 0f, null));
    }
}
