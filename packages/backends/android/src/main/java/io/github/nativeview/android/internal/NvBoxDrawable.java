package io.github.nativeview.android.internal;

import android.graphics.Canvas;
import android.graphics.ColorFilter;
import android.graphics.Outline;
import android.graphics.PixelFormat;
import android.graphics.Rect;
import android.graphics.drawable.Drawable;
import android.os.Build;

/** The background of a view: an {@link NvBoxPainter} filling the drawable's bounds. */
public final class NvBoxDrawable extends Drawable {
    private final NvBoxPainter painter = new NvBoxPainter();
    private final NvBoxContour contour = new NvBoxContour();
    private final boolean paintsBorders;

    /** {@code paintsBorders}: false when the view paints them itself, above its component's paint. */
    public NvBoxDrawable(boolean paintsBorders) { this.paintsBorders = paintsBorders; }

    /** The box to {@link NvBoxPainter#update}; {@link #invalidateSelf} after a change. */
    public NvBoxPainter painter() { return painter; }

    public void setShadowMaskCache(NvShadowMaskCache cache) { painter.setShadowMaskCache(cache); }

    @Override
    public void draw(Canvas canvas) {
        final Rect b = getBounds();
        painter.paintBackground(canvas, b.left, b.top, b.width(), b.height());
        if (paintsBorders) painter.paintBorders(canvas, b.left, b.top, b.width(), b.height());
    }

    @Override
    public void getOutline(Outline outline) {
        final Rect b = getBounds();
        final NvBoxOutline shape = painter.outline();
        // A concave outline throws or fails below API 30, and `border_shape` paints its own shadows.
        if (shape.isShape() || !contour.resolve(shape, b.left, b.top, b.width(), b.height(), 0f)) {
            outline.setEmpty();
        } else if (contour.cornerRadius() >= 0f) {
            outline.setRoundRect(b, contour.cornerRadius());
        } else if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            outline.setPath(contour.path());
        } else {
            outline.setRoundRect(b, Math.min(shape.radiusPx, Math.min(b.width(), b.height()) * 0.5f));
        }
        // It only clips: `z_index` lifts views, and CSS stacking casts no shadow.
        outline.setAlpha(0f);
    }

    @Override public void setAlpha(int alpha) { painter.setAlpha(alpha); invalidateSelf(); }
    @Override public void setColorFilter(ColorFilter filter) { painter.setColorFilter(filter); invalidateSelf(); }
    @SuppressWarnings("deprecation")
    @Override public int getOpacity() { return PixelFormat.TRANSLUCENT; }
}
