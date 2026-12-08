package io.github.nativeview.modules.color_picker;

import android.graphics.Canvas;
import android.graphics.ColorFilter;
import android.graphics.Paint;
import android.graphics.Path;
import android.graphics.PixelFormat;
import android.graphics.Rect;
import android.graphics.RectF;
import android.graphics.drawable.Drawable;

import io.github.nativeview.host.Rgba;

/**
 * Zero-AndroidX {@link Drawable} rendering a rounded color swatch frame with an alpha
 * checkerboard underlay when {@code alpha < 255}, color fill, and outer + inner borders.
 */
final class ColorSwatchDrawable extends Drawable {
    private final Paint fillPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint checkerPaint = new Paint();
    private final Paint strokePaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final RectF outerRect = new RectF();
    private final RectF strokeRect = new RectF();
    private final RectF swatchRect = new RectF();
    private final Path clipPath = new Path();

    private int surfaceArgb;
    private int borderArgb;
    private int swatchRgba;
    private int checkerLightArgb;
    private int checkerDarkArgb;
    private float strokePx = 1f;
    private float radiusPx = 6f;
    private float checkerSizePx = 4f;
    private float padPx = 3f;
    private boolean showOuterFrame = true;
    private boolean compactHexMode;
    private boolean rtl;
    private float density = 1f;

    ColorSwatchDrawable() {
        fillPaint.setStyle(Paint.Style.FILL);
        checkerPaint.setStyle(Paint.Style.FILL);
        checkerPaint.setAntiAlias(false);
        strokePaint.setStyle(Paint.Style.STROKE);
    }

    void configure(
            int surfaceArgb,
            int borderArgb,
            int swatchRgba,
            int checkerLightArgb,
            int checkerDarkArgb,
            float strokePx,
            float radiusPx,
            float checkerSizePx,
            float padPx,
            boolean showOuterFrame) {
        configure(surfaceArgb, borderArgb, swatchRgba, checkerLightArgb, checkerDarkArgb,
                strokePx, radiusPx, checkerSizePx, padPx, showOuterFrame, false, false, 1f);
    }

    void configure(
            int surfaceArgb,
            int borderArgb,
            int swatchRgba,
            int checkerLightArgb,
            int checkerDarkArgb,
            float strokePx,
            float radiusPx,
            float checkerSizePx,
            float padPx,
            boolean showOuterFrame,
            boolean compactHexMode,
            boolean rtl,
            float density) {
        this.surfaceArgb = surfaceArgb;
        this.borderArgb = borderArgb;
        this.swatchRgba = swatchRgba;
        this.checkerLightArgb = checkerLightArgb;
        this.checkerDarkArgb = checkerDarkArgb;
        this.strokePx = Math.max(0f, strokePx);
        this.radiusPx = Math.max(0f, radiusPx);
        this.checkerSizePx = Math.max(2f, checkerSizePx);
        this.padPx = Math.max(0f, padPx);
        this.showOuterFrame = showOuterFrame;
        this.compactHexMode = compactHexMode;
        this.rtl = rtl;
        this.density = Float.isFinite(density) && density > 0f ? density : 1f;
        invalidateSelf();
    }

    RectF swatchBounds() {
        return swatchRect;
    }

    @Override
    public void draw(Canvas canvas) {
        final Rect b = getBounds();
        final float w = b.width();
        final float h = b.height();
        if (w <= 0f || h <= 0f) return;

        final float r = Math.min(radiusPx, Math.min(w, h) * 0.5f);
        outerRect.set(b.left, b.top, b.right, b.bottom);

        if (showOuterFrame) {
            if ((surfaceArgb >>> 24) > 0) {
                fillPaint.setColor(surfaceArgb);
                canvas.drawRoundRect(outerRect, r, r, fillPaint);
            }
            final float bw = Math.min(strokePx, Math.min(w, h) * 0.25f);
            if (bw > 0f && (borderArgb >>> 24) > 0) {
                final float half = bw * 0.5f;
                strokeRect.set(b.left + half, b.top + half, b.right - half, b.bottom - half);
                final float innerR = Math.max(0f, r - half);
                strokePaint.setStrokeWidth(bw);
                strokePaint.setColor(borderArgb);
                canvas.drawRoundRect(strokeRect, innerR, innerR, strokePaint);
            }
        }

        final float inset = showOuterFrame ? Math.min(padPx + strokePx, Math.min(w, h) * 0.25f) : 0f;
        if (showOuterFrame && compactHexMode) {
            final float innerH = Math.max(0f, h - inset * 2f);
            final float maxSw = Math.max(0f, w - inset * 2f);
            final float sw = Math.min(maxSw, Math.max(Math.min(innerH, 16f * density), Math.min(innerH, 32f * density)));
            final float sy = b.top + (h - sw) * 0.5f;
            final float sx = rtl ? (b.right - inset - sw) : (b.left + inset);
            swatchRect.set(sx, sy, sx + sw, sy + sw);
        } else {
            swatchRect.set(b.left + inset, b.top + inset, b.right - inset, b.bottom - inset);
        }
        if (swatchRect.width() <= 0f || swatchRect.height() <= 0f) return;

        final float swR = radiusPx == 0f
                ? 0f
                : Math.min(
                        Math.max(2f * density, r - (showOuterFrame ? 2f * density : 0f)),
                        Math.min(swatchRect.width(), swatchRect.height()) * 0.5f);

        final int a = Rgba.a(swatchRgba);
        if (a < 255) {
            drawCheckerboard(canvas, swatchRect, swR);
        }
        if (a > 0) {
            fillPaint.setColor(Rgba.toArgb(swatchRgba));
            canvas.drawRoundRect(swatchRect, swR, swR, fillPaint);
        }

        final int innerBorder = (borderArgb & 0x00FFFFFF) | (120 << 24);
        strokePaint.setStrokeWidth(1f);
        strokePaint.setColor(innerBorder);
        strokeRect.set(
                swatchRect.left + 0.5f,
                swatchRect.top + 0.5f,
                swatchRect.right - 0.5f,
                swatchRect.bottom - 0.5f);
        if (strokeRect.width() > 0f && strokeRect.height() > 0f) {
            final float ir = Math.max(0f, swR - 0.5f);
            canvas.drawRoundRect(strokeRect, ir, ir, strokePaint);
        }
    }

    private void drawCheckerboard(Canvas canvas, RectF rect, float radius) {
        canvas.save();
        clipPath.reset();
        clipPath.addRoundRect(rect, radius, radius, Path.Direction.CW);
        canvas.clipPath(clipPath);
        checkerPaint.setColor(checkerLightArgb);
        canvas.drawRect(rect, checkerPaint);
        checkerPaint.setColor(checkerDarkArgb);
        final float areaTile = (float) Math.sqrt((rect.width() * rect.height()) / 1024.0);
        final float spanTile = Math.max(rect.width(), rect.height()) / 1024f;
        final float tile = Math.max(checkerSizePx, Math.max(areaTile, spanTile));
        final int cols = (int) Math.ceil(rect.width() / tile);
        final int rows = (int) Math.ceil(rect.height() / tile);
        for (int r = 0; r < rows; r++) {
            final float y = rect.top + r * tile;
            for (int c = 0; c < cols; c++) {
                if (((r + c) & 1) == 1) {
                    final float x = rect.left + c * tile;
                    canvas.drawRect(x, y, x + tile, y + tile, checkerPaint);
                }
            }
        }
        canvas.restore();
    }

    @Override
    public void setAlpha(int alpha) {
        fillPaint.setAlpha(alpha);
        strokePaint.setAlpha(alpha);
        checkerPaint.setAlpha(alpha);
    }

    @Override
    public void setColorFilter(ColorFilter colorFilter) {
        fillPaint.setColorFilter(colorFilter);
        strokePaint.setColorFilter(colorFilter);
        checkerPaint.setColorFilter(colorFilter);
    }

    @SuppressWarnings("deprecation")
    @Override
    public int getOpacity() {
        return PixelFormat.TRANSLUCENT;
    }
}
