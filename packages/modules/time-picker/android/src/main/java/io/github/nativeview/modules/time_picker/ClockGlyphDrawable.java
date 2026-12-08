package io.github.nativeview.modules.time_picker;

import android.graphics.Canvas;
import android.graphics.ColorFilter;
import android.graphics.Paint;
import android.graphics.PixelFormat;
import android.graphics.Rect;
import android.graphics.drawable.Drawable;

/** HiDPI-scaled vector clock glyph drawable sized from {@link TimePickerModel#defaultIconSizeDp()}. */
final class ClockGlyphDrawable extends Drawable {
    private final Paint strokePaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private int sizePx = Math.round(TimePickerModel.defaultIconSizeDp());
    private float density = 1f;
    private int baseColor;
    private int alpha = 255;

    ClockGlyphDrawable() {
        strokePaint.setStyle(Paint.Style.STROKE);
        strokePaint.setStrokeCap(Paint.Cap.ROUND);
    }

    void configure(int colorArgb, float density) {
        final float d = Float.isFinite(density) && density > 0f ? density : 1f;
        this.density = d;
        this.baseColor = colorArgb;
        this.sizePx = Math.max(1, Math.round(TimePickerModel.defaultIconSizeDp() * d));
        invalidateSelf();
    }

    static float strokeWidthPx(float sz, float density) {
        final float d = Float.isFinite(density) && density > 0f ? density : 1f;
        return Math.max(d, Math.min(2f * d, sz * 0.095f));
    }

    int colorArgb() {
        return baseColor;
    }

    @Override
    public int getIntrinsicWidth() {
        return sizePx;
    }

    @Override
    public int getIntrinsicHeight() {
        return sizePx;
    }

    @Override
    public void draw(Canvas canvas) {
        final Rect b = getBounds();
        final float w = b.width() > 0 ? b.width() : sizePx;
        final float h = b.height() > 0 ? b.height() : sizePx;
        final float sz = Math.min(w, h);
        if (sz < 4f) return;

        final float cx = b.left + w * 0.5f;
        final float cy = b.top + h * 0.5f;
        final float radius = Math.max(2f, sz * 0.5f);
        final float strokeW = strokeWidthPx(sz, density);

        final int effectiveAlpha = ((baseColor >>> 24) * alpha + 127) / 255;
        strokePaint.setColor(baseColor);
        strokePaint.setAlpha(effectiveAlpha);
        strokePaint.setStrokeWidth(strokeW);

        canvas.drawCircle(cx, cy, Math.max(1f, radius - strokeW * 0.5f), strokePaint);
        canvas.drawLine(cx, cy, cx, cy - radius * 0.52f, strokePaint);
        canvas.drawLine(cx, cy, cx + radius * 0.36f, cy, strokePaint);
    }

    @Override
    public void setAlpha(int alpha) {
        this.alpha = Math.max(0, Math.min(255, alpha));
        invalidateSelf();
    }

    @Override
    public void setColorFilter(ColorFilter colorFilter) {
        strokePaint.setColorFilter(colorFilter);
        invalidateSelf();
    }

    @SuppressWarnings("deprecation")
    @Override
    public int getOpacity() {
        return PixelFormat.TRANSLUCENT;
    }
}
