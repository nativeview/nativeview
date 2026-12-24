package io.github.nativeview.android.internal;

import android.graphics.Canvas;
import android.graphics.ColorFilter;
import android.graphics.LinearGradient;
import android.graphics.Matrix;
import android.graphics.Paint;
import android.graphics.Path;
import android.graphics.RadialGradient;
import android.graphics.Rect;
import android.graphics.Shader;
import android.graphics.SweepGradient;
import android.os.Build;

import io.github.nativeview.host.BackgroundFill;
import io.github.nativeview.host.Rgba;

import java.util.Objects;

/**
 * Shared solid, wide-color, and gradient fill painter with bounds-keyed {@link Shader} caching.
 * Used by both {@link NvBoxViews.ContinuousBoxDrawable} and {@link NvBoxShapeDrawable}.
 */
final class NvBackgroundFillPainter {
    private final Paint fillPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final float[] gradGeom = new float[4];
    private final Matrix gradMatrix = new Matrix();

    private BackgroundFill bgFill;
    private int bgArgb;
    private long bgWideColor;
    private boolean hasWideFill;
    private int paintAlpha = 255;

    private Shader cachedShader;
    private float cachedShaderW = -1f, cachedShaderH = -1f;
    private int cachedShaderLeft = Integer.MIN_VALUE, cachedShaderTop = Integer.MIN_VALUE;

    NvBackgroundFillPainter() {
        fillPaint.setStyle(Paint.Style.FILL);
    }

    boolean hasWideColor() { return hasWideFill; }
    long getFillColorLong() { return bgWideColor; }
    int getFillColorArgb() { return bgArgb; }
    BackgroundFill getBackgroundFill() { return bgFill; }

    boolean equalsState(BackgroundFill fill, int argb, long wideColor, boolean wide) {
        return Objects.equals(this.bgFill, fill)
                && this.bgArgb == argb
                && this.hasWideFill == wide
                && (!wide || this.bgWideColor == wideColor);
    }

    void update(BackgroundFill fill, int argb, long wideColor, boolean wide) {
        this.bgFill = fill;
        this.bgArgb = argb;
        this.bgWideColor = wideColor;
        this.hasWideFill = wide;
        this.cachedShader = null;
        this.cachedShaderW = -1f;
    }

    void paint(Canvas canvas, Path path, Rect b, float w, float h) {
        if (bgFill != null && bgFill.isGradient()) {
            final int stops = bgFill.stopCount();
            if (stops <= 0) return;
            if (stops == 1) {
                final int c = bgFill.stopRgba(0);
                if (Rgba.a(c) == 0) return;
                fillPaint.setShader(null);
                fillPaint.setColor(Rgba.toArgb(c));
                applyDrawableAlpha();
                canvas.drawPath(path, fillPaint);
                return;
            }
            if (cachedShader == null || cachedShaderW != w || cachedShaderH != h
                    || cachedShaderLeft != b.left || cachedShaderTop != b.top) {
                cachedShader = buildGradientShader(bgFill, b.left, b.top, w, h);
                cachedShaderW = w;
                cachedShaderH = h;
                cachedShaderLeft = b.left;
                cachedShaderTop = b.top;
            }
            if (cachedShader != null) {
                fillPaint.setColor(0xFFFFFFFF);
                fillPaint.setAlpha(paintAlpha);
                fillPaint.setShader(cachedShader);
                canvas.drawPath(path, fillPaint);
                fillPaint.setShader(null);
            } else if (bgFill.isRadial()) {
                final int c = bgFill.stopRgba(stops - 1);
                if (Rgba.a(c) != 0) {
                    fillPaint.setShader(null);
                    fillPaint.setColor(Rgba.toArgb(c));
                    applyDrawableAlpha();
                    canvas.drawPath(path, fillPaint);
                }
            }
            return;
        }
        if (hasWideFill || (bgArgb >>> 24) != 0) {
            fillPaint.setShader(null);
            if (hasWideFill && Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                fillPaint.setColor(bgWideColor);
            } else {
                fillPaint.setColor(bgArgb);
            }
            applyDrawableAlpha();
            canvas.drawPath(path, fillPaint);
        }
    }

    private void applyDrawableAlpha() {
        if (paintAlpha != 255) {
            fillPaint.setAlpha((fillPaint.getAlpha() * paintAlpha) / 255);
        }
    }

    void setAlpha(int alpha) {
        paintAlpha = Math.max(0, Math.min(255, alpha));
        fillPaint.setAlpha(paintAlpha);
    }

    void setColorFilter(ColorFilter cf) {
        fillPaint.setColorFilter(cf);
    }

    private Shader buildGradientShader(BackgroundFill fill, float x, float y, float w, float h) {
        final int[] colors = fill.stopArgbsCopy();
        final float[] positions = fill.stopOffsetsCopy();
        if (fill.isLinear()) {
            fill.linearEndpoints(x, y, w, h, gradGeom);
            return new LinearGradient(
                    gradGeom[0], gradGeom[1], gradGeom[2], gradGeom[3], colors, positions, Shader.TileMode.CLAMP);
        }
        if (fill.isConic()) {
            fill.conicGeometry(x, y, w, h, gradGeom);
            final float cx = gradGeom[0], cy = gradGeom[1], startRad = gradGeom[2];
            final SweepGradient grad = new SweepGradient(cx, cy, colors, positions);
            gradMatrix.reset();
            // Android SweepGradient starts at 3 o'clock clockwise; CSS conic 0° is 12 o'clock clockwise.
            gradMatrix.setRotate((float) Math.toDegrees(startRad) - 90f, cx, cy);
            grad.setLocalMatrix(gradMatrix);
            return grad;
        }
        fill.radialGeometry(x, y, w, h, gradGeom);
        final float cx = gradGeom[0], cy = gradGeom[1], rx = gradGeom[2], ry = gradGeom[3];
        if (rx <= 1e-6f || ry <= 1e-6f) return null;
        final float r = Math.max(rx, ry);
        final RadialGradient grad = new RadialGradient(cx, cy, r, colors, positions, Shader.TileMode.CLAMP);
        if (Math.abs(rx - ry) > 1e-4f) {
            gradMatrix.reset();
            gradMatrix.setScale(rx / r, ry / r, cx, cy);
            grad.setLocalMatrix(gradMatrix);
        }
        return grad;
    }
}
