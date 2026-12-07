package io.github.nativeview.modules.charts;

import android.graphics.Canvas;
import android.graphics.Paint;

/**
 * Package-private treemap and heatmap {@link Canvas} drawing passes for {@link ChartCanvasView}.
 */
final class ChartMatrixDrawer {
    private ChartMatrixDrawer() {}

    static int scaleAlpha(int argb, float alphaScale) {
        final int a = Math.max(0, Math.min(255, Math.round(((argb >>> 24) & 0xFF) * alphaScale)));
        return (argb & 0x00FF_FFFF) | (a << 24);
    }

    static void drawTreemap(
            Canvas canvas,
            ChartRenderCache layout,
            ChartModel.Palette pal,
            ChartModel.Selection selected,
            ChartRenderCache.DrawScratch s) {
        final ChartLayout.Rect plot = layout.plot;
        final ChartLayout.Treemap tm = layout.treemap;
        final float d = layout.density;
        final Paint paint = s.paint;
        final Paint textPaint = s.textPaint;
        paint.setPathEffect(null);

        final int gc = tm.groups.size();
        for (int i = 0; i < gc; i++) {
            final ChartLayout.TreemapGroupRect g = tm.groups.get(i);
            final float gx = plot.x + g.normRect.x * plot.w;
            final float gy = plot.y + g.normRect.y * plot.h;
            final float gw = g.normRect.w * plot.w;
            final float gh = g.normRect.h * plot.h;
            paint.setStyle(Paint.Style.FILL);
            paint.setColor(pal.colorArgb(ChartModel.ColorSlot.SURFACE));
            s.rectF.set(gx, gy, gx + gw, gy + gh);
            canvas.drawRoundRect(s.rectF, 6f * d, 6f * d, paint);
            paint.setStyle(Paint.Style.STROKE);
            paint.setStrokeWidth(1f * d);
            paint.setColor(pal.colorArgb(ChartModel.ColorSlot.GRID));
            canvas.drawRoundRect(s.rectF, 6f * d, 6f * d, paint);
            if (g.showHeader) {
                final String hdr = layout.treemapGroupLabels[i];
                if (!hdr.isEmpty()) {
                    canvas.save();
                    canvas.clipRect(s.rectF);
                    textPaint.setTextSize(10f * d);
                    textPaint.setColor(pal.colorArgb(ChartModel.ColorSlot.TEXT));
                    textPaint.setTextAlign(Paint.Align.LEFT);
                    canvas.drawText(hdr, gx + 6f * d, gy + 14f * d, textPaint);
                    canvas.restore();
                }
            }
        }
        final float hatchStep = 10f * d;
        final float tileRadius = 4f * d;
        final int focusArgb = pal.colorArgb(ChartModel.ColorSlot.FOCUS);
        final int tc = tm.tiles.size();
        for (int i = 0; i < tc; i++) {
            final ChartLayout.TreemapTileRect t = tm.tiles.get(i);
            final float tx = plot.x + t.normRect.x * plot.w;
            final float ty = plot.y + t.normRect.y * plot.h;
            final float tw = t.normRect.w * plot.w;
            final float th = t.normRect.h * plot.h;
            final boolean isSelected = selected != null
                    && selected.groupIdx == t.groupIdx
                    && selected.itemIdx == t.itemIdx;
            final int argb = pal.colorArgb(t.item.colorSlot);
            paint.setStyle(Paint.Style.FILL);
            paint.setColor(scaleAlpha(argb, isSelected ? 0.38f : 0.22f));
            s.rectF.set(tx, ty, tx + tw, ty + th);
            canvas.drawRoundRect(s.rectF, tileRadius, tileRadius, paint);
            if (t.item.hatched && tw > 1f && th > 1f) {
                paint.setStyle(Paint.Style.STROKE);
                paint.setStrokeWidth(1.5f * d);
                paint.setColor((argb & 0x00FF_FFFF) | 0x6100_0000);
                canvas.save();
                canvas.clipRect(s.rectF);
                for (float off = -th; off < tw + th; off += hatchStep) {
                    canvas.drawLine(tx + off, ty + th, tx + off + th, ty, paint);
                }
                canvas.restore();
            }
            if (tw >= 1f && th >= 1f) {
                paint.setStyle(Paint.Style.STROKE);
                if (isSelected) {
                    paint.setStrokeWidth(2.25f * d);
                    paint.setColor(focusArgb);
                } else {
                    paint.setStrokeWidth(1f * d);
                    paint.setColor(scaleAlpha(argb, 0.75f));
                }
                canvas.drawRoundRect(s.rectF, tileRadius, tileRadius, paint);
            }
            if (t.showLabel) {
                canvas.save();
                canvas.clipRect(s.rectF);
                textPaint.setTextSize(11f * d);
                textPaint.setColor(pal.colorArgb(ChartModel.ColorSlot.TEXT));
                textPaint.setTextAlign(Paint.Align.LEFT);
                canvas.drawText(layout.treemapTileLabels[i], tx + 4f * d, ty + 14f * d, textPaint);
                if (t.showDetail && !layout.treemapTileDetails[i].isEmpty()) {
                    textPaint.setTextSize(9.5f * d);
                    textPaint.setColor(pal.colorArgb(ChartModel.ColorSlot.TEXT_MUTED));
                    canvas.drawText(layout.treemapTileDetails[i], tx + 4f * d, ty + 27f * d, textPaint);
                }
                canvas.restore();
            }
        }
    }

    static void drawHeatmap(
            Canvas canvas,
            ChartRenderCache layout,
            ChartModel.Palette pal,
            ChartModel.Selection selected,
            ChartRenderCache.DrawScratch s) {
        final ChartLayout.Rect plot = layout.plot;
        final float d = layout.density;
        final Paint paint = s.paint;
        final Paint textPaint = s.textPaint;
        paint.setPathEffect(null);

        // Y-axis row labels
        if (layout.heatmapYLabels.length > 0 && layout.hmRows > 0) {
            textPaint.setTextSize(10f * d);
            textPaint.setColor(pal.colorArgb(ChartModel.ColorSlot.TEXT_MUTED));
            textPaint.setTextAlign(Paint.Align.RIGHT);
            canvas.save();
            canvas.clipRect(0f, plot.y, Math.max(0f, plot.x - 2f * d), plot.bottom());
            for (int ri = 0; ri < layout.heatmapYLabels.length; ri++) {
                final String lbl = layout.heatmapYLabels[ri];
                if (lbl.isEmpty()) continue;
                final float cy = plot.y + ri * (layout.hmCellH + layout.hmGap) + layout.hmCellH * 0.5f + 3.5f * d;
                canvas.drawText(lbl, plot.x - 6f * d, cy, textPaint);
            }
            canvas.restore();
        }

        // X-axis column labels
        if (layout.heatmapXLabels.length > 0 && layout.hmCols > 0) {
            textPaint.setTextSize(10f * d);
            textPaint.setColor(pal.colorArgb(ChartModel.ColorSlot.TEXT_MUTED));
            textPaint.setTextAlign(Paint.Align.CENTER);
            for (int k = 0; k < layout.hmXTickIndices.length; k++) {
                final int ci = layout.hmXTickIndices[k];
                if (ci < 0 || ci >= layout.heatmapXLabels.length) continue;
                final String lbl = layout.heatmapXLabels[ci];
                if (lbl.isEmpty()) continue;
                final float cx = plot.x + ci * (layout.hmCellW + layout.hmGap) + layout.hmCellW * 0.5f;
                canvas.drawText(lbl, cx, plot.bottom() + 14f * d, textPaint);
            }
        }

        // Cells + clipped/truncated text
        final float r = 4f * d;
        final int focusArgb = pal.colorArgb(ChartModel.ColorSlot.FOCUS);
        final int cc = layout.heatmap.size();
        for (int i = 0; i < cc; i++) {
            final ChartLayout.HeatmapCellRect c = layout.heatmap.get(i);
            final boolean isSelected = selected != null
                    && selected.groupIdx == c.cell.row
                    && selected.itemIdx == c.cell.col;
            final int argb = pal.colorArgb(c.cell.colorSlot);
            paint.setStyle(Paint.Style.FILL);
            paint.setColor(scaleAlpha(argb, isSelected ? 0.42f : 0.28f));
            s.rectF.set(c.rect.x, c.rect.y, c.rect.right(), c.rect.bottom());
            canvas.drawRoundRect(s.rectF, r, r, paint);
            if (c.rect.w >= 1f && c.rect.h >= 1f) {
                paint.setStyle(Paint.Style.STROKE);
                if (isSelected) {
                    paint.setStrokeWidth(2.25f * d);
                    paint.setColor(focusArgb);
                } else {
                    paint.setStrokeWidth(1f * d);
                    paint.setColor(scaleAlpha(argb, 0.80f));
                }
                canvas.drawRoundRect(s.rectF, r, r, paint);
            }
            final String lbl = layout.heatmapCellLabels[i];
            if (!lbl.isEmpty()) {
                canvas.save();
                canvas.clipRect(s.rectF);
                textPaint.setTextSize(10f * d);
                textPaint.setColor(pal.colorArgb(ChartModel.ColorSlot.TEXT));
                textPaint.setTextAlign(Paint.Align.CENTER);
                canvas.drawText(lbl, c.rect.x + c.rect.w * 0.5f, c.rect.y + c.rect.h * 0.5f + 3.5f * d, textPaint);
                canvas.restore();
            }
        }
    }
}
