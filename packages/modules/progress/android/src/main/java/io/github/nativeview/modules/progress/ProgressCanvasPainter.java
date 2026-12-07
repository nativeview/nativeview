package io.github.nativeview.modules.progress;

import android.graphics.Canvas;
import android.graphics.Paint;
import android.graphics.Path;
import android.graphics.RectF;
import io.github.nativeview.host.Rgba;
import io.github.nativeview.host.SceneReader;
import io.github.nativeview.host.SceneSemantics;
import io.github.nativeview.host.TableReader;
import io.github.nativeview.host.generated.NvTables;

/**
 * Reusable zero-steady-state-allocation Android {@link Canvas} painter for {@code nv.progress}
 * matching {@code nativeview-progress-skia} (determinate, {@code countsDown}, indeterminate centered
 * capsule, and timer-interval progress with inherited {@code Typography} color fallback).
 *
 * <p>Shared by {@link NvProgressAndroidComponent} (Android Views) and
 * {@code NvProgressComposeComponent} (Jetpack Compose).
 */
public final class ProgressCanvasPainter {
    private final Paint fillPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final RectF trackRect = new RectF();
    private final RectF segRect = new RectF();
    private final Path clipPath = new Path();

    public ProgressCanvasPainter() {
        fillPaint.setStyle(Paint.Style.FILL);
    }

    /**
     * Returns {@code true} when {@code nodeIndex} owns at least one visual child that should
     * override standalone progress rendering, ignoring {@code display:none}, inline, and hoisted
     * overlay children.
     */
    public static boolean hasVisualChildren(
            SceneReader scene, int nodeIndex, TableReader layoutTable) {
        if (scene == null || nodeIndex <= 0) return false;
        final int count = scene.childCount(nodeIndex);
        for (int k = 0; k < count; k++) {
            final int childId = scene.childId(nodeIndex, k);
            final int childIdx = scene.resolve(childId);
            if (childIdx <= 0 || !scene.isLive(childIdx)) continue;
            if (isNonVisualChild(scene, childIdx, layoutTable)) continue;
            return true;
        }
        return false;
    }

    private static boolean isNonVisualChild(
            SceneReader scene, int childIdx, TableReader layoutTable) {
        if (scene.isInline(childIdx) || SceneSemantics.isHoisted(scene, childIdx)) return true;
        if (SceneSemantics.displayNone(scene, childIdx)) return true;
        if (layoutTable != null) {
            final int layoutRow = scene.rowOf(layoutTable, childIdx);
            if (layoutRow >= 0
                    && layoutTable.u32(layoutRow, NvTables.Layout.DISPLAY) == NvTables.Values.Display.NONE) {
                return true;
            }
        }
        return false;
    }

    /**
     * Paints a rounded progress bar into {@code (0, 0, widthPx, heightPx)} at {@code density}.
     *
     * @param fractionOrNaN resolved fraction in {@code [0, 1]}, or {@link Float#NaN} for indeterminate mode.
     */
    public boolean draw(
            Canvas canvas,
            float widthPx,
            float heightPx,
            float density,
            float fractionOrNaN,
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
            if (Float.isNaN(fractionOrNaN)) {
                segX = widthPx * 0.325f;
                segW = widthPx * 0.35f;
                hasSegment = true;
            } else if (fractionOrNaN > 0f) {
                segX = 0f;
                segW = widthPx * Math.min(1f, fractionOrNaN);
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
