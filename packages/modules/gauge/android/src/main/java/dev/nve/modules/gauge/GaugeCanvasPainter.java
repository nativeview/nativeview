package dev.nve.modules.gauge;

import android.graphics.Canvas;
import android.graphics.Paint;
import android.graphics.Path;
import android.graphics.RectF;
import android.graphics.Typeface;
import dev.nve.host.Rgba;
import dev.nve.host.SceneReader;
import dev.nve.host.SceneSemantics;
import dev.nve.host.TableReader;
import dev.nve.host.generated.NveTables;

/**
 * Reusable zero-steady-state-allocation Android {@link Canvas} painter for {@code nve.gauge}
 * matching {@code nve-gauge-skia} (circular ring/arc + centered {@code valueText}, and linear
 * rounded bar with inherited {@code Typography} color fallback).
 *
 * <p>Shared by {@link NveGaugeAndroidComponent} (Android Views) and
 * {@code NveGaugeComposeComponent} (Jetpack Compose).
 */
public final class GaugeCanvasPainter {
    private static final int COLOR_BIT = NveTables.Typography.COLOR.explicitMask();

    private final Paint fillPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint strokePaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint textPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint.FontMetrics fontMetrics = new Paint.FontMetrics();
    private final RectF ovalRect = new RectF();
    private final RectF trackRect = new RectF();
    private final RectF fillRect = new RectF();
    private final Path clipPath = new Path();

    public GaugeCanvasPainter() {
        fillPaint.setStyle(Paint.Style.FILL);
        strokePaint.setStyle(Paint.Style.STROKE);
        strokePaint.setStrokeCap(Paint.Cap.ROUND);
        textPaint.setTextAlign(Paint.Align.CENTER);
        textPaint.setTypeface(Typeface.DEFAULT_BOLD);
    }

    /** Resolves inherited {@code nve.typography.color} (falling back to {@link SceneSemantics#DEFAULT_COLOR}). */
    public static int resolveInheritedColor(SceneReader scene, int nodeIndex) {
        if (scene == null || nodeIndex <= 0) return SceneSemantics.DEFAULT_COLOR;
        final TableReader typo = scene.findTable(NveTables.Typography.KEY);
        if (typo == null) return SceneSemantics.DEFAULT_COLOR;
        for (int i = nodeIndex, steps = 0; i > 0 && steps < scene.nodeCapacity(); steps++) {
            final int row = scene.rowOf(typo, i);
            if (row >= 0 && (typo.explicitMask(row) & COLOR_BIT) != 0) {
                return typo.color(row, NveTables.Typography.COLOR);
            }
            final int parent = scene.parent(i);
            i = parent == 0 ? 0 : scene.resolve(parent);
        }
        return SceneSemantics.DEFAULT_COLOR;
    }

    /** Paints a circular or linear gauge into {@code (0, 0, widthPx, heightPx)} at {@code density}. */
    public boolean draw(
            Canvas canvas,
            float widthPx,
            float heightPx,
            float density,
            float fraction,
            boolean circular,
            String valueText,
            boolean hasTint,
            int tintRgba,
            int inheritedColorRgba) {
        if (canvas == null
                || !Float.isFinite(widthPx)
                || !Float.isFinite(heightPx)
                || widthPx <= 0f
                || heightPx <= 0f) {
            return false;
        }
        final float d = (Float.isFinite(density) && density > 0f) ? density : 1f;
        final float frac = Float.isFinite(fraction) ? clamp(fraction, 0f, 1f) : 0f;
        final int fgRgba = hasTint ? tintRgba : inheritedColorRgba;
        final int fgArgb = Rgba.toArgb(fgRgba);
        final int fgAlpha = fgRgba >>> 24;
        final int trackAlpha = Math.max(24, (fgAlpha * 51 + 127) / 255);
        final int trackArgb = (trackAlpha << 24) | (fgArgb & 0x00FF_FFFF);

        final int saved = canvas.save();
        try {
            canvas.clipRect(0f, 0f, widthPx, heightPx);
            if (circular) {
                return drawCircular(canvas, widthPx, heightPx, d, frac, valueText, fgArgb, trackArgb, inheritedColorRgba);
            }
            return drawLinear(canvas, widthPx, heightPx, d, frac, fgArgb, trackArgb);
        } finally {
            canvas.restoreToCount(saved);
        }
    }

    private boolean drawCircular(
            Canvas canvas,
            float w,
            float h,
            float d,
            float frac,
            String valueText,
            int fgArgb,
            int trackArgb,
            int inheritedColorRgba) {
        final float diameter = Math.min(w, h);
        final float strokeW = Math.min(clamp(diameter * 0.14f, 2.0f * d, 12.0f * d), diameter * 0.45f);
        final float radius = (diameter - strokeW) * 0.5f;
        if (radius <= 0f) return false;

        final float cx = w * 0.5f;
        final float cy = h * 0.5f;
        strokePaint.setStrokeWidth(strokeW);
        strokePaint.setColor(trackArgb);
        canvas.drawCircle(cx, cy, radius, strokePaint);

        if (frac > 0f) {
            ovalRect.set(cx - radius, cy - radius, cx + radius, cy + radius);
            strokePaint.setColor(fgArgb);
            canvas.drawArc(ovalRect, -90f, frac * 360f, false, strokePaint);
        }

        if (valueText != null && !valueText.isEmpty()) {
            textPaint.setTextSize(clamp(diameter * 0.25f, 8.0f * d, 28.0f * d));
            textPaint.setColor(Rgba.toArgb(inheritedColorRgba));
            textPaint.getFontMetrics(fontMetrics);
            final float baselineY = cy - (fontMetrics.ascent + fontMetrics.descent) * 0.5f;
            canvas.drawText(valueText, cx, baselineY, textPaint);
        }
        return true;
    }

    private boolean drawLinear(Canvas canvas, float w, float h, float d, float frac, int fgArgb, int trackArgb) {
        final float barH = (h <= 12.0f * d) ? h : 8.0f * d;
        final float y = (h - barH) * 0.5f;
        final float r = barH * 0.5f;
        trackRect.set(0f, y, w, y + barH);

        fillPaint.setColor(trackArgb);
        canvas.drawRoundRect(trackRect, r, r, fillPaint);

        if (frac > 0f) {
            final float fillW = w * frac;
            fillRect.set(0f, y, fillW, y + barH);
            clipPath.rewind();
            clipPath.addRoundRect(trackRect, r, r, Path.Direction.CW);
            final int clipSaved = canvas.save();
            try {
                canvas.clipPath(clipPath);
                fillPaint.setColor(fgArgb);
                canvas.drawRoundRect(fillRect, r, r, fillPaint);
            } finally {
                canvas.restoreToCount(clipSaved);
            }
        }
        return true;
    }

    private static float clamp(float value, float min, float max) {
        return Math.max(min, Math.min(max, value));
    }
}
