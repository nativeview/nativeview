package io.github.nativeview.modules.charts;

import android.graphics.Canvas;

/**
 * Reusable stateful {@link Canvas} chart painter caching {@link ChartRenderCache} and
 * {@link ChartRenderCache.DrawScratch} across frames for zero steady-state allocations.
 *
 * <p>Shared by {@link NvChartsAndroidComponent} (Android Views) and
 * {@code NvChartsComposeComponent} (Jetpack Compose).
 */
public final class ChartPainter {
    private final ChartRenderCache.DrawScratch scratch = new ChartRenderCache.DrawScratch();
    private ChartRenderCache cachedLayout;

    /** Paints {@code model} into {@code (0, 0, widthPx, heightPx)} at {@code density}. */
    public boolean draw(Canvas canvas, ChartModel model, float widthPx, float heightPx, float density) {
        if (canvas == null
                || model == null
                || !Float.isFinite(widthPx)
                || !Float.isFinite(heightPx)
                || widthPx <= 0f
                || heightPx <= 0f) {
            return false;
        }
        final float d = (Float.isFinite(density) && density > 0f) ? density : 1f;
        if (cachedLayout == null
                || cachedLayout.spec != model.spec
                || cachedLayout.width != widthPx
                || cachedLayout.height != heightPx
                || cachedLayout.density != d) {
            cachedLayout = ChartRenderCache.compute(model.spec, widthPx, heightPx, d);
        }
        final int saved = canvas.save();
        try {
            canvas.clipRect(0f, 0f, widthPx, heightPx);
            ChartCanvasView.render(canvas, cachedLayout, model.palette, model.selected, scratch);
            return true;
        } finally {
            canvas.restoreToCount(saved);
        }
    }

    public void clear() {
        cachedLayout = null;
    }
}
