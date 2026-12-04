package dev.nve.modules.progress;

import android.graphics.Canvas;
import android.graphics.Paint;
import android.graphics.Path;
import android.graphics.RectF;
import dev.nve.host.Rgba;
import dev.nve.host.SceneReader;
import dev.nve.host.SceneSemantics;
import dev.nve.host.TableReader;
import dev.nve.host.generated.NveTables;

/**
 * Reusable zero-steady-state-allocation Android {@link Canvas} painter for {@code nve.progress}
 * matching {@code nve-progress-skia} (determinate, {@code countsDown}, indeterminate centered
 * capsule, and timer-interval progress with inherited {@code Typography} color fallback).
 *
 * <p>Shared by {@link NveProgressAndroidComponent} (Android Views) and
 * {@code NveProgressComposeComponent} (Jetpack Compose).
 */
public final class ProgressCanvasPainter {
    private static final int COLOR_BIT = NveTables.Typography.COLOR.explicitMask();

    private final Paint fillPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final RectF trackRect = new RectF();
    private final RectF segRect = new RectF();
    private final Path clipPath = new Path();

    public ProgressCanvasPainter() {
        fillPaint.setStyle(Paint.Style.FILL);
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

    /**
     * Paints a rounded progress bar into {@code (0, 0, widthPx, heightPx)} at {@code density}.
     *
     * @param fraction resolved fraction in {@code [0, 1]}, or {@code null} for indeterminate mode.
     */
    public boolean draw(
            Canvas canvas,
            float widthPx,
            float heightPx,
            float density,
            Float fraction,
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
        final int fgRgba = hasTint ? tintRgba : inheritedColorRgba;
        final int fgArgb = Rgba.toArgb(fgRgba);
        final int bgAlpha = Math.max(24, ((fgRgba >>> 24) * 51 + 127) / 255);
        final int bgArgb = (bgAlpha << 24) | (fgArgb & 0x00FF_FFFF);

        final float barH = (heightPx <= 12.0f * d) ? heightPx : 8.0f * d;
        final float top = (heightPx - barH) * 0.5f;
        final float rad = barH * 0.5f;
        trackRect.set(0f, top, widthPx, top + barH);

        final int saved = canvas.save();
        try {
            canvas.clipRect(0f, 0f, widthPx, heightPx);
            fillPaint.setColor(bgArgb);
            canvas.drawRoundRect(trackRect, rad, rad, fillPaint);

            final float segX;
            final float segW;
            final boolean hasSegment;
            if (fraction == null) {
                segX = widthPx * 0.325f;
                segW = widthPx * 0.35f;
                hasSegment = true;
            } else if (fraction > 0f) {
                segX = 0f;
                segW = widthPx * Math.min(1f, fraction);
                hasSegment = true;
            } else {
                segX = 0f;
                segW = 0f;
                hasSegment = false;
            }

            if (hasSegment) {
                clipPath.rewind();
                clipPath.addRoundRect(trackRect, rad, rad, Path.Direction.CW);
                final int clipSaved = canvas.save();
                try {
                    canvas.clipPath(clipPath);
                    fillPaint.setColor(fgArgb);
                    segRect.set(segX, top, segX + segW, top + barH);
                    canvas.drawRoundRect(segRect, rad, rad, fillPaint);
                } finally {
                    canvas.restoreToCount(clipSaved);
                }
            }
            return true;
        } finally {
            canvas.restoreToCount(saved);
        }
    }
}
