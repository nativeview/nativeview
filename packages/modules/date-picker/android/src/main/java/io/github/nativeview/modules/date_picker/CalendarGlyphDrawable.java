package io.github.nativeview.modules.date_picker;

import android.graphics.Canvas;
import android.graphics.ColorFilter;
import android.graphics.Paint;
import android.graphics.PixelFormat;
import android.graphics.Rect;
import android.graphics.RectF;
import android.graphics.drawable.Drawable;

/** Vector calendar glyph drawable sized from generated {@link DatePickerModel#defaultIconSizeDp()}. */
final class CalendarGlyphDrawable extends Drawable {
    private final Paint strokePaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint fillPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final RectF bodyRect = new RectF();
    private int sizePx = Math.round(DatePickerModel.defaultIconSizeDp());
    private int baseColor;
    private int alpha = 255;

    CalendarGlyphDrawable() {
        strokePaint.setStyle(Paint.Style.STROKE);
        strokePaint.setStrokeCap(Paint.Cap.ROUND);
        fillPaint.setStyle(Paint.Style.FILL);
    }

    void configure(int colorArgb, float density) {
        final float d = Float.isFinite(density) && density > 0f ? density : 1f;
        this.baseColor = colorArgb;
        this.sizePx = Math.max(1, Math.round(DatePickerModel.defaultIconSizeDp() * d));
        invalidateSelf();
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
        final float left = b.left + (w - sz) * 0.5f;
        final float cy = b.top + h * 0.5f;
        final float top = cy - sz * 0.5f + sz * 0.08f;
        final float bodyH = sz * 0.84f;
        final float strokeW = Math.max(1f, Math.min(2f, sz * 0.09f));
        final float r = Math.max(1f, sz * 0.14f);

        final int effectiveAlpha = ((baseColor >>> 24) * alpha + 127) / 255;
        strokePaint.setColor(baseColor);
        strokePaint.setAlpha(effectiveAlpha);
        strokePaint.setStrokeWidth(strokeW);
        fillPaint.setColor(baseColor);
        fillPaint.setAlpha(effectiveAlpha);

        bodyRect.set(left, top, left + sz, top + bodyH);
        canvas.drawRoundRect(bodyRect, r, r, strokePaint);

        final float barY = top + bodyH * 0.32f;
        canvas.drawLine(left, barY, left + sz, barY, strokePaint);

        final float ringTop = cy - sz * 0.5f;
        final float ringBot = top + sz * 0.14f;
        canvas.drawLine(left + sz * 0.28f, ringTop, left + sz * 0.28f, ringBot, strokePaint);
        canvas.drawLine(left + sz * 0.72f, ringTop, left + sz * 0.72f, ringBot, strokePaint);

        final float dotR = Math.max(0.75f, sz * 0.065f);
        for (int rowI = 0; rowI < 2; rowI++) {
            final float dy = barY + (bodyH * 0.68f) * (rowI == 0 ? 0.35f : 0.72f);
            for (int colI = 0; colI < 2; colI++) {
                final float dx = left + sz * (colI == 0 ? 0.34f : 0.66f);
                canvas.drawCircle(dx, dy, dotR, fillPaint);
            }
        }
    }

    @Override
    public void setAlpha(int alpha) {
        this.alpha = Math.max(0, Math.min(255, alpha));
        invalidateSelf();
    }

    @Override
    public void setColorFilter(ColorFilter colorFilter) {
        strokePaint.setColorFilter(colorFilter);
        fillPaint.setColorFilter(colorFilter);
        invalidateSelf();
    }

    @SuppressWarnings("deprecation")
    @Override
    public int getOpacity() {
        return PixelFormat.TRANSLUCENT;
    }
}
