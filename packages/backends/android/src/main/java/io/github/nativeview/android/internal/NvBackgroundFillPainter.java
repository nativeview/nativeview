package io.github.nativeview.android.internal;

import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.ColorFilter;
import android.graphics.ColorSpace;
import android.graphics.LinearGradient;
import android.graphics.Matrix;
import android.graphics.Paint;
import android.graphics.RadialGradient;
import android.graphics.Shader;
import android.graphics.SweepGradient;
import android.os.Build;

import io.github.nativeview.host.BackgroundFill;
import io.github.nativeview.host.Rgba;

import java.util.Objects;

/** Fills a contour with {@code Visual::background} or {@code Visual::background_fill}: solid, wide-gamut, or gradient. */
public final class NvBackgroundFillPainter {
    private final Paint paint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private BackgroundFill fill;
    private int background;
    /** Solid color of the current fill; {@code 0} when it is transparent or a gradient. */
    private int argb;
    /** {@link Color#pack}ed color of a wide-gamut fill, {@code 0} without one. */
    private long wideColor;
    private int alpha = 255;

    private Shader shader;
    private boolean shaderBuilt;
    private float shaderX, shaderY, shaderW, shaderH;

    /** Sets {@code Visual::background_fill} over {@code Visual::background}; {@code true} when the paint changed. */
    public boolean update(BackgroundFill nextFill, int backgroundRgba) {
        if (background == backgroundRgba && Objects.equals(fill, nextFill)) return false;
        fill = nextFill;
        background = backgroundRgba;
        shader = null;
        shaderBuilt = false;
        wideColor = 0L;
        argb = 0;
        if (nextFill == null) argb = Rgba.toArgb(backgroundRgba);
        else if (nextFill.isSolid()) argb = Rgba.toArgb(nextFill.solidRgba);
        else if (nextFill.isGradient()) {
            // One stop is that color.
            if (nextFill.stopCount() == 1) argb = Rgba.toArgb(nextFill.stopRgba(0));
        } else if (nextFill.hasVisibleAlpha()) {
            argb = nextFill.toSrgbArgb();
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) wideColor = pack(nextFill);
        }
        return true;
    }

    public boolean isVisible() {
        return fill != null && !fill.isSolid() ? fill.hasVisibleAlpha() : (argb >>> 24) != 0;
    }

    public BackgroundFill fill() { return fill; }

    /** sRGB color of a solid or wide-gamut fill. */
    public int argb() { return argb; }

    /** {@link Color#pack}ed color of a wide-gamut fill, {@code 0} without one. */
    public long wideColor() { return wideColor; }

    public void setAlpha(int next) { alpha = Math.max(0, Math.min(255, next)); }

    public void setColorFilter(ColorFilter filter) { paint.setColorFilter(filter); }

    /** Fills {@code contour}; a gradient spans the box {@code (x, y, w, h)}. */
    public void paint(Canvas canvas, NvBoxContour contour, float x, float y, float w, float h) {
        if (fill != null && fill.isGradient() && fill.stopCount() > 1) {
            if (!shaderBuilt || shaderX != x || shaderY != y || shaderW != w || shaderH != h) {
                shader = gradient(fill, x, y, w, h);
                shaderX = x; shaderY = y; shaderW = w; shaderH = h;
                shaderBuilt = true;
            }
            if (shader != null) {
                paint.setShader(shader);
                paint.setColor(0xFFFFFFFF);
                paint.setAlpha(alpha);
                contour.draw(canvas, paint);
                paint.setShader(null);
                return;
            }
            // A radial gradient without an extent shows its last stop.
            drawColor(canvas, contour, Rgba.toArgb(fill.stopRgba(fill.stopCount() - 1)));
            return;
        }
        if (wideColor != 0L && Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            paint.setColor(wideColor);
            scaleAlpha();
            contour.draw(canvas, paint);
        } else {
            drawColor(canvas, contour, argb);
        }
    }

    private void drawColor(Canvas canvas, NvBoxContour contour, int color) {
        if ((color >>> 24) == 0) return;
        paint.setColor(color);
        scaleAlpha();
        contour.draw(canvas, paint);
    }

    private void scaleAlpha() {
        if (alpha != 255) paint.setAlpha(paint.getAlpha() * alpha / 255);
    }

    private static long pack(BackgroundFill c) {
        final float a = Math.max(0f, Math.min(1f, c.a));
        if (c.r >= 0f && c.r <= 1f && c.g >= 0f && c.g <= 1f && c.b >= 0f && c.b <= 1f) {
            switch (c.colorSpace) {
                case SRGB: return Color.pack(c.r, c.g, c.b, a, ColorSpace.get(ColorSpace.Named.SRGB));
                case DISPLAY_P3: return Color.pack(c.r, c.g, c.b, a, ColorSpace.get(ColorSpace.Named.DISPLAY_P3));
                case REC2020: return Color.pack(c.r, c.g, c.b, a, ColorSpace.get(ColorSpace.Named.BT2020));
                default: break;
            }
        }
        final float[] linear = new float[3];
        c.toLinearSrgb(linear);
        final ColorSpace space = ColorSpace.get(ColorSpace.Named.LINEAR_EXTENDED_SRGB);
        for (int i = 0; i < 3; i++) {
            linear[i] = Math.max(space.getMinValue(i), Math.min(space.getMaxValue(i), linear[i]));
        }
        return Color.pack(linear[0], linear[1], linear[2], a, space);
    }

    private static Shader gradient(BackgroundFill fill, float x, float y, float w, float h) {
        final int[] colors = fill.stopArgbsCopy();
        final float[] offsets = fill.stopOffsetsCopy();
        final float[] g = new float[4];
        if (fill.isLinear()) {
            fill.linearEndpoints(x, y, w, h, g);
            return new LinearGradient(g[0], g[1], g[2], g[3], colors, offsets, Shader.TileMode.CLAMP);
        }
        if (fill.isConic()) {
            fill.conicGeometry(x, y, w, h, g);
            return conic(g[0], g[1], g[2], colors, offsets);
        }
        fill.radialGeometry(x, y, w, h, g);
        return radial(g[0], g[1], g[2], g[3], colors, offsets);
    }

    /** A CSS conic gradient: {@code startRad} counts from 12 o'clock, Android's sweep from 3 o'clock. */
    static Shader conic(float cx, float cy, float startRad, int[] colors, float[] offsets) {
        final SweepGradient shader = new SweepGradient(cx, cy, colors, offsets);
        final Matrix matrix = new Matrix();
        matrix.setRotate((float) Math.toDegrees(startRad) - 90f, cx, cy);
        shader.setLocalMatrix(matrix);
        return shader;
    }

    /** An elliptical radial gradient; {@code null} when it has no extent. */
    static Shader radial(float cx, float cy, float rx, float ry, int[] colors, float[] offsets) {
        if (rx <= 1e-6f || ry <= 1e-6f) return null;
        final float r = Math.max(rx, ry);
        final RadialGradient shader = new RadialGradient(cx, cy, r, colors, offsets, Shader.TileMode.CLAMP);
        if (Math.abs(rx - ry) > 1e-4f) {
            final Matrix matrix = new Matrix();
            matrix.setScale(rx / r, ry / r, cx, cy);
            shader.setLocalMatrix(matrix);
        }
        return shader;
    }
}
