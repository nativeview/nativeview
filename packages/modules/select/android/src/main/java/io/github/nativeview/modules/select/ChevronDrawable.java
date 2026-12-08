package io.github.nativeview.modules.select;

import android.graphics.Canvas;
import android.graphics.ColorFilter;
import android.graphics.Paint;
import android.graphics.PixelFormat;
import android.graphics.Rect;
import android.graphics.drawable.Drawable;

/** RTL-aware downward chevron drawable sized from generated {@link SelectModel#defaultChevronSizeDp()}. */
final class ChevronDrawable extends Drawable {
    private final Paint paint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private float density = 1f;
    private boolean rtl;
    private int baseColor;
    private int alpha = 255;

    ChevronDrawable() {
        paint.setStyle(Paint.Style.STROKE);
        paint.setStrokeCap(Paint.Cap.ROUND);
    }

    void configure(int colorArgb, float density, boolean rtl) {
        this.baseColor = colorArgb;
        this.density = Float.isFinite(density) && density > 0f ? density : 1f;
        this.rtl = rtl;
        invalidateSelf();
    }

    int colorArgb() {
        return baseColor;
    }

    boolean isRtl() {
        return rtl;
    }

    @Override
    public void draw(Canvas canvas) {
        final Rect b = getBounds();
        final float w = b.width();
        final float h = b.height();
        if (w <= 0f || h <= 0f) return;
        final float padX = SelectModel.defaultPaddingXDp() * density;
        final float maxSz = Math.min(h * 0.5f, Math.max(0f, w - padX * 2f));
        final float sz = Math.min(SelectModel.defaultChevronSizeDp() * density, maxSz);
        if (sz < 4f) return;
        final float cx = rtl ? (b.left + padX + sz * 0.5f) : (b.right - padX - sz * 0.5f);
        final float cy = b.top + h * 0.5f;
        final float halfW = sz * 0.32f;
        final float halfH = sz * 0.18f;
        final float strokeW = Math.max(1.25f * density, Math.min(2.25f * density, sz * 0.14f));
        paint.setColor(baseColor);
        paint.setAlpha(((baseColor >>> 24) * alpha + 127) / 255);
        paint.setStrokeWidth(strokeW);
        canvas.drawLine(cx - halfW, cy - halfH, cx, cy + halfH, paint);
        canvas.drawLine(cx, cy + halfH, cx + halfW, cy - halfH, paint);
    }

    @Override
    public void setAlpha(int alpha) {
        this.alpha = Math.max(0, Math.min(255, alpha));
        invalidateSelf();
    }

    @Override
    public void setColorFilter(ColorFilter colorFilter) {
        paint.setColorFilter(colorFilter);
        invalidateSelf();
    }

    @SuppressWarnings("deprecation")
    @Override
    public int getOpacity() {
        return PixelFormat.TRANSLUCENT;
    }
}
