package io.github.nativeview.modules.toggle;

import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.Paint;
import android.graphics.RectF;
import io.github.nativeview.host.Rgba;

/**
 * Reusable zero-steady-state-allocation Android {@link Canvas} painter for {@code nv.toggle}
 * matching {@code nativeview-toggle-skia} (capsule track + circular thumb, disabled alpha, visual-child
 * deferral ignoring {@code display:none} and hidden inputs).
 *
 * <p>Shared by {@link NvToggleAndroidComponent} (Android Views) and
 * {@code NvToggleComposeComponent} (Jetpack Compose).
 */
public final class ToggleCanvasPainter {
    /** Default checked track tint: {@code Rgba::rgb(0, 122, 255)} packed little-endian RGBA8888. */
    public static final int DEFAULT_CHECKED_TINT_RGBA = 0xFFFF7A00;

    private final Paint fillPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final RectF trackRect = new RectF();

    public ToggleCanvasPainter() {
        fillPaint.setStyle(Paint.Style.FILL);
    }

    /** Paints a capsule toggle into {@code (0, 0, widthPx, heightPx)} at {@code density}. */
    public boolean draw(
            Canvas canvas,
            float widthPx,
            float heightPx,
            float density,
            boolean checked,
            boolean disabled,
            boolean hasTint,
            int tintRgba) {
        if (canvas == null
                || !Float.isFinite(widthPx)
                || !Float.isFinite(heightPx)
                || widthPx <= 0f
                || heightPx <= 0f) {
            return false;
        }
        final float d = (Float.isFinite(density) && density > 0f) ? density : 1f;
        final float trackH = Math.min(heightPx, widthPx / 1.5f);
        final float trackW = Math.min(trackH * 1.8f, widthPx);
        if (trackH <= 0f || trackW <= 0f) return false;

        final float ox = (widthPx - trackW) * 0.5f;
        final float oy = (heightPx - trackH) * 0.5f;
        final float radius = trackH * 0.5f;

        final int trackArgb;
        if (checked) {
            final int base = hasTint ? tintRgba : DEFAULT_CHECKED_TINT_RGBA;
            final int baseA = base >>> 24;
            final int alpha = disabled ? (baseA / 2) : baseA;
            trackArgb = (alpha << 24) | (Rgba.toArgb(base) & 0x00FF_FFFF);
        } else {
            trackArgb = Color.argb(disabled ? 48 : 96, 142, 142, 147);
        }

        final float inset = Math.min(clamp(trackH * 0.1f, 1.5f * d, 3.0f * d), trackH * 0.4f);
        final float thumbR = Math.max(1.0f * d, trackH * 0.5f - inset);
        final float thumbCx = checked ? (ox + trackW - inset - thumbR) : (ox + inset + thumbR);
        final float thumbCy = oy + trackH * 0.5f;
        final int thumbArgb = Color.argb(disabled ? 180 : 255, 255, 255, 255);

        final int saved = canvas.save();
        try {
            canvas.clipRect(0f, 0f, widthPx, heightPx);
            trackRect.set(ox, oy, ox + trackW, oy + trackH);
            fillPaint.setColor(trackArgb);
            canvas.drawRoundRect(trackRect, radius, radius, fillPaint);

            fillPaint.setColor(thumbArgb);
            canvas.drawCircle(thumbCx, thumbCy, thumbR, fillPaint);
            return true;
        } finally {
            canvas.restoreToCount(saved);
        }
    }

    private static float clamp(float value, float min, float max) {
        return Math.max(min, Math.min(max, value));
    }
}
