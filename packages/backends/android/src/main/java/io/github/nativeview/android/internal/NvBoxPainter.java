package io.github.nativeview.android.internal;

import android.graphics.Canvas;
import android.graphics.ColorFilter;

import io.github.nativeview.host.BackgroundFill;
import io.github.nativeview.host.BoxBorders;
import io.github.nativeview.host.generated.NvBoxShadowsView;

import java.util.Objects;

/**
 * Paints one box for Android Views ({@link NvBoxDrawable}) and Jetpack Compose: shadows, fill, and
 * borders along one {@link NvBoxOutline}. It takes plain values and a {@link Canvas}, keeps what it
 * resolved for the last geometry, and allocates nothing in steady state.
 */
public final class NvBoxPainter {
    private final NvBackgroundFillPainter fill = new NvBackgroundFillPainter();
    private final NvBorderPainter borders = new NvBorderPainter();
    private final NvBoxContour outer = new NvBoxContour();
    private final NvBoxContour padding = new NvBoxContour();
    private NvShapeShadowPainter shadowPainter;
    private NvShadowMaskCache shadowMaskCache;
    private NvBoxOutline outline = NvBoxOutline.of(null, 0f, false, 1f, null);
    private NvBoxShadowsView shadows;
    private int alpha = 255;
    private ColorFilter colorFilter;

    /** Physical width of a border: like in CSS, whole device pixels, and at least one. */
    public static float borderPx(float dp, float density) {
        return dp > 0f ? Math.max(1f, Math.round(dp * density)) : 0f;
    }

    /** Sets everything the box shows; {@code true} when a repaint is due. */
    public boolean update(
            NvBoxOutline nextOutline, BackgroundFill nextFill, int backgroundRgba,
            BoxBorders.Resolved nextBorders, NvBoxShadowsView nextShadows) {
        boolean changed = !outline.equals(nextOutline) || !Objects.equals(shadows, nextShadows);
        if (changed) {
            outline = nextOutline;
            shadows = nextShadows;
        }
        changed |= fill.update(nextFill, backgroundRgba);
        changed |= borders.update(nextBorders, nextOutline.density);
        return changed;
    }

    public void setShadowMaskCache(NvShadowMaskCache cache) {
        this.shadowMaskCache = cache;
        if (shadowPainter != null) shadowPainter.setMaskCache(cache);
    }

    public NvBoxOutline outline() { return outline; }

    public NvBackgroundFillPainter fill() { return fill; }

    /** Whether the box itself shows anything. */
    public boolean isVisible() {
        return fill.isVisible() || borders.isVisible() || shadows != null;
    }

    void setAlpha(int next) {
        alpha = next;
        fill.setAlpha(next);
        borders.setAlpha(next);
        if (shadowPainter != null) shadowPainter.setAlpha(next);
    }

    void setColorFilter(ColorFilter next) {
        colorFilter = next;
        fill.setColorFilter(next);
        borders.setColorFilter(next);
        if (shadowPainter != null) shadowPainter.setColorFilter(next);
    }

    /** Paints the outer shadows, the fill, and the inset shadows of the box at {@code (x, y, w, h)} px. */
    public void paintBackground(Canvas canvas, float x, float y, float w, float h) {
        if (!outer.resolve(outline, x, y, w, h, 0f)) return;
        if (shadows == null) {
            fill.paint(canvas, outer, x, y, w, h);
            return;
        }
        if (shadowPainter == null) {
            shadowPainter = new NvShapeShadowPainter();
            shadowPainter.setMaskCache(shadowMaskCache);
            shadowPainter.setAlpha(alpha);
            shadowPainter.setColorFilter(colorFilter);
        }
        final float border = borders.evenWidth();
        shadowPainter.paintOuter(canvas, shadows, outline, outer.path(), x, y, w, h, border);
        fill.paint(canvas, outer, x, y, w, h);
        if (NvShapeShadowPainter.hasInset(shadows) && padding.resolve(outline, x, y, w, h, border)) {
            shadowPainter.paintInset(canvas, shadows, outline, padding.path(), x, y, w, h, border);
        }
    }

    /** Paints the borders. They belong above the background and below the box's children. */
    public void paintBorders(Canvas canvas, float x, float y, float w, float h) {
        if (outer.resolve(outline, x, y, w, h, 0f)) borders.paint(canvas, outline, outer, x, y, w, h);
    }

    /** Clips to the box outline, as a component that paints the box's content must. */
    public void clipToOutline(Canvas canvas, float x, float y, float w, float h) {
        outer.resolve(outline, x, y, w, h, 0f);
        outer.clip(canvas);
    }

    /** Whether the borders take space, so that the padding box is smaller than the box. */
    public boolean hasInsetPaddingBox() {
        final float[] b = borders.widths;
        return b[0] > 0f || b[1] > 0f || b[2] > 0f || b[3] > 0f;
    }

    /** Resolves the padding box, to which {@code overflow} clips children, into {@code out}. */
    public boolean resolvePaddingBox(NvBoxContour out, float x, float y, float w, float h) {
        final float[] b = borders.widths;
        return out.resolve(outline, x, y, w, h, b[0], b[1], b[2], b[3]);
    }
}
